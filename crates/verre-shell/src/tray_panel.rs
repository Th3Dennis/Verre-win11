use std::rc::Rc;
use std::time::{Duration, Instant};

use verre_core::config::{Appearance, Config};
use verre_core::{theme, tray_order};
use verre_render::d2d::{
    Align, Bitmap, Color, DrawError, Factory, LayeredTarget, Rect, TextFormat,
};

use crate::sys::{self, Event, Input, Monitor, OwnedWindow, TrayIcon};
use crate::ShellError;

const PANEL_CLASS: &str = "VerreTrayPanel";
const TEXT_FONTS: [&str; 2] = ["Segoe UI Variable Text", "Segoe UI"];
const COLUMNS: usize = 6;
const CELL: f32 = 36.0;
// The size apps make their tray icons for
const ICON: f32 = 16.0;
const PAD: f32 = 10.0;
const LABEL: f32 = 26.0;
const DROP: f32 = 6.0;
const DRAG_THRESHOLD: f32 = 5.0;
const VK_ESCAPE: u32 = 0x1b;
const REOPEN_GUARD: Duration = Duration::from_millis(300);

#[derive(Clone, Copy)]
struct Press {
    index: usize,
    x: f32,
    y: f32,
}

// The dragged icon already sits in the cell it would be dropped in
#[derive(Clone, Copy)]
struct Drag {
    start: usize,
    index: usize,
    x: f32,
    y: f32,
}

struct Panel {
    window: OwnedWindow,
    target: Option<LayeredTarget>,
    monitor: Monitor,
    anchor: i32,
    icons: Vec<TrayIcon>,
    keys: Vec<String>,
    bitmaps: Vec<Option<Bitmap>>,
    origin: (i32, i32),
    // Screen position while the mouse is over the panel, decides which cell is lit after icons changed
    mouse: Option<(i32, i32)>,
    hover: Option<usize>,
    press: Option<Press>,
    drag: Option<Drag>,
}

// Glass grid with the notification area icons of other apps, opened from the menu bar arrow
pub struct TrayPanel {
    factory: Rc<Factory>,
    label: TextFormat,
    appearance: Appearance,
    bar_height: f32,
    order: Vec<String>,
    panel: Option<Panel>,
    closed_at: Option<Instant>,
}

impl TrayPanel {
    pub fn new(config: &Config) -> Result<Self, ShellError> {
        let factory = Factory::shared()?;
        let label = Self::label_font(&factory, config.appearance.font_scale)?;
        Ok(Self {
            factory,
            label,
            appearance: config.appearance.clone(),
            bar_height: config.menubar.height as f32,
            order: config.menubar.tray_order.clone(),
            panel: None,
            closed_at: None,
        })
    }

    fn label_font(factory: &Factory, scale: f32) -> Result<TextFormat, ShellError> {
        let font = TEXT_FONTS
            .into_iter()
            .find(|name| factory.has_font(name))
            .unwrap_or(TEXT_FONTS[1]);
        Ok(factory.text_format(font, 11.0 * scale, 400, Align::Center)?)
    }

    pub fn apply_config(&mut self, config: &Config) -> Result<(), ShellError> {
        if config.appearance.font_scale != self.appearance.font_scale {
            self.label = Self::label_font(&self.factory, config.appearance.font_scale)?;
        }
        self.appearance = config.appearance.clone();
        self.bar_height = config.menubar.height as f32;
        self.order.clone_from(&config.menubar.tray_order);
        self.load_icons();
        self.render();
        Ok(())
    }

    // anchor is the screen x the panel centres on, in pixels
    pub fn toggle(&mut self, anchor: i32) {
        if self.panel.is_some() {
            self.close();
        } else if self.closed_at.is_none_or(|at| at.elapsed() > REOPEN_GUARD) {
            self.open(anchor);
        }
    }

    fn open(&mut self, anchor: i32) {
        let window = match sys::create_tray_panel_window(PANEL_CLASS) {
            Ok(window) => window,
            Err(e) => {
                log::error!("tray panel window failed: {e}");
                return;
            }
        };
        let monitor = sys::cursor_monitor();
        self.panel = Some(Panel {
            window,
            target: None,
            monitor,
            anchor,
            icons: Vec::new(),
            keys: Vec::new(),
            bitmaps: Vec::new(),
            origin: (0, 0),
            mouse: None,
            hover: None,
            press: None,
            drag: None,
        });
        self.load_icons();
        self.render();
        if let Some(panel) = &self.panel {
            panel.window.show();
            sys::activate_window(panel.window.hwnd());
            log::info!("tray panel opened with {} icons", panel.icons.len());
        }
    }

    fn close(&mut self) {
        if self.panel.take().is_some() {
            self.closed_at = Some(Instant::now());
        }
    }

    fn load_icons(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        // The cells must not change under a pressed button, releasing it loads the icons
        if panel.press.is_some() {
            return;
        }
        let icons = sys::tray_icons();
        let keys: Vec<String> = icons.iter().map(TrayIcon::key).collect();
        let arranged = tray_order::arrange(&self.order, &keys);
        panel.icons = arranged.iter().map(|&i| icons[i].clone()).collect();
        panel.keys = arranged.iter().map(|&i| keys[i].clone()).collect();
        panel.bitmaps.clear();
    }

    // Returns the new order of the icons after one was dragged
    pub fn handle(&mut self, event: Event) -> Option<Vec<String>> {
        self.panel.as_ref()?;
        match event {
            Event::TrayPanel(input) => return self.input(input),
            Event::TrayChanged => {
                self.load_icons();
                self.render();
            }
            Event::ThemeChanged | Event::DisplayChanged => self.render(),
            _ => {}
        }
        None
    }

    fn size(count: usize) -> (f32, f32) {
        let columns = count.clamp(1, COLUMNS);
        let rows = count.div_ceil(COLUMNS).max(1);
        (
            PAD * 2.0 + columns as f32 * CELL,
            PAD * 2.0 + rows as f32 * CELL + LABEL,
        )
    }

    fn cell(index: usize) -> Rect {
        let (col, row) = (index % COLUMNS, index / COLUMNS);
        let left = PAD + col as f32 * CELL;
        let top = PAD + row as f32 * CELL;
        Rect::new(left, top, left + CELL, top + CELL)
    }

    // The cell an icon is dropped in, the closest one when the mouse is outside of all cells
    fn nearest(count: usize, x: f32, y: f32) -> usize {
        let step = |v: f32, cells: usize| (((v - PAD) / CELL).max(0.0) as usize).min(cells - 1);
        let last = count.saturating_sub(1);
        (step(y, last / COLUMNS + 1) * COLUMNS + step(x, COLUMNS)).min(last)
    }

    fn dips(panel: &Panel, x: i32, y: i32) -> (f32, f32) {
        let scale = panel.monitor.dpi as f32 / 96.0;
        (x as f32 / scale, y as f32 / scale)
    }

    fn hit(panel: &Panel, x: i32, y: i32) -> Option<usize> {
        let (x, y) = Self::dips(panel, x, y);
        (0..panel.icons.len()).find(|&i| Self::cell(i).contains(x, y))
    }

    fn drag(panel: &mut Panel, x: f32, y: f32) {
        let Some(press) = panel.press else { return };
        let drag = match panel.drag {
            Some(drag) => drag,
            None if (x - press.x).hypot(y - press.y) > DRAG_THRESHOLD => Drag {
                start: press.index,
                index: press.index,
                x,
                y,
            },
            None => return,
        };
        let to = Self::nearest(panel.icons.len(), x, y);
        if to != drag.index {
            let icon = panel.icons.remove(drag.index);
            panel.icons.insert(to, icon);
            let key = panel.keys.remove(drag.index);
            panel.keys.insert(to, key);
            if drag.index.max(to) < panel.bitmaps.len() {
                let bitmap = panel.bitmaps.remove(drag.index);
                panel.bitmaps.insert(to, bitmap);
            }
        }
        panel.drag = Some(Drag {
            index: to,
            x,
            y,
            ..drag
        });
    }

    fn input(&mut self, input: Input) -> Option<Vec<String>> {
        let panel = self.panel.as_mut()?;
        match input {
            Input::Key(VK_ESCAPE) | Input::Deactivated => self.close(),
            Input::Move { x, y } => {
                panel.mouse = Some((panel.origin.0 + x, panel.origin.1 + y));
                let hover = Self::hit(panel, x, y);
                let (dx, dy) = Self::dips(panel, x, y);
                Self::drag(panel, dx, dy);
                if panel.drag.is_some() {
                    self.render();
                } else if hover != panel.hover {
                    panel.hover = hover;
                    self.render();
                }
            }
            Input::Leave if panel.press.is_none() => {
                panel.mouse = None;
                self.render();
            }
            Input::Down { x, y } => {
                let index = Self::hit(panel, x, y);
                let (x, y) = Self::dips(panel, x, y);
                panel.press = index.map(|index| Press { index, x, y });
            }
            Input::Up { .. } if panel.drag.is_some() => {
                panel.press = None;
                let drag = panel.drag.take()?;
                let moved = drag.index != drag.start;
                if moved {
                    self.order = tray_order::merge(&self.order, &panel.keys);
                }
                self.load_icons();
                self.render();
                return moved.then(|| self.order.clone());
            }
            Input::CaptureLost if panel.press.is_some() => {
                panel.press = None;
                panel.drag = None;
                self.load_icons();
                self.render();
            }
            Input::Menu { .. } if panel.drag.is_some() => {}
            Input::Up { x, y } | Input::Menu { x, y } => {
                let pressed = panel.press.take().is_some();
                let right = matches!(input, Input::Menu { .. });
                let Some(index) = Self::hit(panel, x, y) else {
                    if pressed {
                        self.load_icons();
                        self.render();
                    }
                    return None;
                };
                let icon = panel.icons[index].clone();
                // Close first so the app's window or menu can take the focus
                self.close();
                let (sx, sy) = sys::cursor_point();
                icon.click(right, sx, sy);
            }
            _ => {}
        }
        None
    }

    // Shortens text that is wider than the panel, it would be cut off on both sides otherwise
    fn fitted(&self, mut text: String, width: f32) -> String {
        if self.factory.text_width(&self.label, &text) <= width {
            return text;
        }
        while text.pop().is_some() {
            let short = format!("{}\u{2026}", text.trim_end());
            if self.factory.text_width(&self.label, &short) <= width {
                return short;
            }
        }
        text
    }

    fn render(&mut self) {
        let Some(mut panel) = self.panel.take() else {
            return;
        };
        let (width, height) = Self::size(panel.icons.len());
        let scale = panel.monitor.dpi as f32 / 96.0;
        let size = (
            (width * scale).ceil() as u32,
            (height * scale).ceil() as u32,
        );
        let monitor = panel.monitor;
        let left =
            (panel.anchor - size.0 as i32 / 2).clamp(monitor.left, monitor.right - size.0 as i32);
        let top = monitor.top + ((self.bar_height + DROP) * scale).round() as i32;
        panel.origin = (left, top);
        panel.hover = panel
            .mouse
            .and_then(|(x, y)| Self::hit(&panel, x - left, y - top));
        if let Some(drag) = panel.drag {
            panel.hover = Some(drag.index);
        }
        if panel.target.as_ref().is_some_and(|t| t.size() != size) {
            panel.target = None;
        }
        if panel.target.is_none() {
            panel.bitmaps.clear();
            match self.factory.layered(size.0, size.1, monitor.dpi as f32) {
                Ok(target) => panel.target = Some(target),
                Err(e) => {
                    log::error!("tray panel surface failed: {e}");
                    self.panel = Some(panel);
                    return;
                }
            }
        }
        let icon_px = (ICON * scale).round();
        if let (Some(target), true) = (&panel.target, panel.bitmaps.is_empty()) {
            panel.bitmaps = panel
                .icons
                .iter()
                .map(|icon| {
                    let i = icon.icon.as_ref()?.shrunk(icon_px as u32);
                    target
                        .target()
                        .bitmap(&i.bgra, i.width, i.height)
                        .inspect_err(|e| log::warn!("tray icon bitmap failed: {e}"))
                        .ok()
                })
                .collect();
        }
        let dark = theme::is_dark(self.appearance.theme);
        let tint = self.appearance.tint_opacity.clamp(0.0, 1.0);
        let white = |a| Color::rgba(1.0, 1.0, 1.0, a);
        let black = |a| Color::rgba(0.0, 0.0, 0.0, a);
        // Nearly opaque, widget text behind the panel would show between the icons
        let (base, rim, text, highlight) = if dark {
            (
                Color::rgba(0.11, 0.11, 0.13, 0.88 + 0.12 * tint),
                white(0.3),
                white(0.9),
                white(0.14),
            )
        } else {
            (
                Color::rgba(0.95, 0.95, 0.96, 0.9 + 0.1 * tint),
                white(0.85),
                black(0.85),
                black(0.08),
            )
        };
        let radius = 14.0_f32.max(self.appearance.corner_radius as f32);
        let label = panel
            .hover
            .map(|i| self.fitted(panel.icons[i].label(), width - PAD * 2.0))
            .unwrap_or_else(|| {
                if panel.icons.is_empty() {
                    "No apps in the background".into()
                } else {
                    String::new()
                }
            });
        let result = panel.target.as_ref().map(|target| {
            target.draw(&self.factory, |canvas| {
                let full = Rect::new(0.5, 0.5, width - 0.5, height - 0.5);
                canvas.stroke_rounded_rect(full, radius, 1.0, black(0.25));
                let inner = Rect::new(1.0, 1.0, width - 1.0, height - 1.0);
                canvas.fill_rounded_rect(inner, radius - 0.5, base);
                canvas.stroke_rounded_rect(
                    Rect::new(1.5, 1.5, width - 1.5, height - 1.5),
                    radius - 1.0,
                    1.0,
                    rim,
                );
                // On whole pixels, in between them the icons would get blurry
                let draw = |bitmap: &Bitmap, (cx, cy): (f32, f32), opacity: f32| {
                    let edge = |center: f32| (center * scale - icon_px / 2.0).round() / scale;
                    let (left, top, size) = (edge(cx), edge(cy), icon_px / scale);
                    let rect = Rect::new(left, top, left + size, top + size);
                    canvas.bitmap(bitmap, rect, opacity);
                };
                for (i, bitmap) in panel.bitmaps.iter().enumerate() {
                    let cell = Self::cell(i);
                    if panel.hover == Some(i) {
                        let pad = 2.0;
                        let back = Rect::new(
                            cell.left + pad,
                            cell.top + pad,
                            cell.right - pad,
                            cell.bottom - pad,
                        );
                        canvas.fill_rounded_rect(back, 8.0, highlight);
                        if panel.drag.is_some() {
                            canvas.stroke_rounded_rect(back, 8.0, 1.5, text);
                        }
                    }
                    if let Some(bitmap) = bitmap {
                        let dragged = panel.drag.is_some_and(|d| d.index == i);
                        let opacity = if dragged { 0.3 } else { 1.0 };
                        draw(bitmap, cell.center(), opacity);
                    }
                }
                let line = Rect::new(PAD, height - PAD - LABEL, width - PAD, height - PAD);
                canvas.text(&self.label, &label, line, text);
                let dragged = panel
                    .drag
                    .and_then(|d| Some((d, panel.bitmaps.get(d.index)?.as_ref()?)));
                if let Some((drag, bitmap)) = dragged {
                    let half = ICON / 2.0;
                    let x = drag.x.clamp(half, width - half);
                    let y = drag.y.clamp(half, height - half);
                    draw(bitmap, (x, y), 1.0);
                }
            })
        });
        match result {
            Some(Ok(())) => {
                if let Some(target) = &panel.target {
                    if let Err(e) = target.present(panel.window.hwnd(), left, top) {
                        log::error!("tray panel present failed: {e}");
                    }
                }
            }
            Some(Err(DrawError::Recreate)) => panel.target = None,
            Some(Err(DrawError::Other(e))) => log::error!("tray panel draw failed: {e}"),
            None => {}
        }
        self.panel = Some(panel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons_drop_in_the_nearest_cell() {
        for i in 0..8 {
            let (x, y) = TrayPanel::cell(i).center();
            assert_eq!(TrayPanel::nearest(8, x, y), i);
        }
        assert_eq!(TrayPanel::nearest(8, -50.0, -50.0), 0);
        assert_eq!(TrayPanel::nearest(8, 900.0, 20.0), 5);
        assert_eq!(TrayPanel::nearest(8, 900.0, 900.0), 7);
        assert_eq!(TrayPanel::nearest(1, 900.0, 900.0), 0);
    }
}
