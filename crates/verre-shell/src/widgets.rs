use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use verre_core::config::{Config, Widgets as WidgetsConfig};
use verre_render::d2d::{Align, Canvas, Color, DrawError, Factory, Rect, TextFormat};
use verre_render::surface::Surface;

use crate::sys::{self, Event, LocalTime, OwnedWindow};
use crate::weather::{self, Sky, Weather};
use crate::ShellError;

const WIDGET_CLASS: &str = "VerreWidgets";
const TEXT_FONTS: [&str; 2] = ["Segoe UI Variable Display", "Segoe UI"];
const ICON_FONTS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];
const SIZE: f32 = 164.0;
const GAP: f32 = 18.0;
const MARGIN: f32 = 20.0;
const RADIUS: f32 = 26.0;
const MIDNIGHT_TIMER: usize = 1;
const WEATHER_TIMER: usize = 2;
const WEATHER_EVERY: Duration = Duration::from_secs(30 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

// 0 is Monday
pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const OFFSETS: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sunday_based =
        (y + y / 4 - y / 100 + y / 400 + OFFSETS[month as usize - 1] + day as i32).rem_euclid(7);
    ((sunday_based + 6) % 7) as u32
}

// Day numbers laid out in weeks starting on first_day, None for the blanks
pub fn month_grid(year: i32, month: u32, first_day: u32) -> Vec<[Option<u32>; 7]> {
    let lead = (weekday(year, month, 1) + 7 - first_day) % 7;
    let days = days_in_month(year, month);
    let cells = (lead + days).div_ceil(7) * 7;
    (0..cells)
        .map(|i| (i >= lead && i - lead < days).then(|| i - lead + 1))
        .collect::<Vec<_>>()
        .chunks(7)
        .map(|week| week.try_into().unwrap_or([None; 7]))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Calendar,
    Weather,
}

struct Fonts {
    caption: TextFormat,
    day: TextFormat,
    day_bold: TextFormat,
    title: TextFormat,
    big: TextFormat,
    body: TextFormat,
    icon: TextFormat,
}

impl Fonts {
    fn new(factory: &Factory, scale: f32) -> Result<Self, ShellError> {
        let pick = |names: [&'static str; 2]| {
            names
                .into_iter()
                .find(|name| factory.has_font(name))
                .unwrap_or(names[1])
        };
        let text = pick(TEXT_FONTS);
        let format =
            |size: f32, weight, align| factory.text_format(text, size * scale, weight, align);
        Ok(Self {
            caption: format(11.0, 700, Align::Leading)?,
            day: format(11.0, 500, Align::Center)?,
            day_bold: format(11.0, 700, Align::Center)?,
            title: format(15.0, 600, Align::Leading)?,
            big: format(42.0, 300, Align::Leading)?,
            body: format(13.0, 600, Align::Leading)?,
            icon: factory.text_format(pick(ICON_FONTS), 16.0 * scale, 400, Align::Center)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Forecast {
    Unset,
    Ready(Weather),
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub weather_failed: bool,
    pub pixels: Vec<u8>,
}

const FRAME_MAGIC: &[u8; 4] = b"VWF1";

impl Frame {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(13 + self.pixels.len());
        out.extend_from_slice(FRAME_MAGIC);
        out.extend_from_slice(&self.width.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.push(u8::from(self.weather_failed));
        out.extend_from_slice(&self.pixels);
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let rest = bytes.strip_prefix(FRAME_MAGIC)?;
        let (width, rest) = rest.split_first_chunk::<4>()?;
        let (height, rest) = rest.split_first_chunk::<4>()?;
        let (failed, pixels) = rest.split_first()?;
        let (width, height) = (u32::from_le_bytes(*width), u32::from_le_bytes(*height));
        (pixels.len() == width as usize * height as usize * 4).then(|| Self {
            width,
            height,
            weather_failed: *failed != 0,
            pixels: pixels.to_vec(),
        })
    }
}

fn kinds(config: &WidgetsConfig) -> Vec<Kind> {
    let mut kinds = Vec::new();
    if config.calendar {
        kinds.push(Kind::Calendar);
    }
    if config.weather {
        kinds.push(Kind::Weather);
    }
    kinds
}

// Runs in the `verre --widgets` helper: fetches the forecast, draws the tiles side by side and hands back the pixels
pub fn render_frame(config: &Config) -> Result<Option<Frame>, ShellError> {
    let widgets = &config.widgets;
    let kinds = kinds(widgets);
    if kinds.is_empty() {
        return Ok(None);
    }
    let forecast = if widgets.weather && !widgets.city.trim().is_empty() {
        let url = weather::forecast_url(widgets.latitude, widgets.longitude, widgets.fahrenheit);
        match sys::http_get(&url).map(|body| weather::parse_forecast(&body)) {
            Ok(Some(weather)) => Forecast::Ready(weather),
            Ok(None) => Forecast::Failed,
            Err(e) => {
                eprintln!("weather request failed: {e}");
                Forecast::Failed
            }
        }
    } else {
        Forecast::Unset
    };
    sys::set_dpi_aware();
    let monitor = sys::primary_monitor();
    let dpi = monitor.dpi as f32 * zoom(widgets.scale);
    let scale = dpi / 96.0;
    let tile = (SIZE * scale).ceil() as u32;
    let size = (tile * kinds.len() as u32, tile);
    let factory = Factory::shared()?;
    let fonts = Fonts::new(&factory, config.appearance.font_scale)?;
    let target = factory.layered(size.0, size.1, dpi)?;
    let palette = Palette::new(config.appearance.tint_opacity);
    let first_day = sys::first_day_of_week();
    let drawn = target.draw(&factory, |canvas| {
        let painter = Painter {
            canvas,
            factory: &factory,
            fonts: &fonts,
            palette: &palette,
        };
        for (i, kind) in kinds.iter().enumerate() {
            let left = (i as u32 * tile) as f32 / scale;
            let rect = Rect::new(left, 0.0, left + SIZE, SIZE);
            painter.glass(rect);
            match kind {
                Kind::Calendar => painter.calendar(rect, first_day),
                Kind::Weather => painter.weather(rect, widgets, &forecast),
            }
        }
    });
    match drawn {
        Ok(()) => Ok(Some(Frame {
            width: size.0,
            height: size.1,
            weather_failed: forecast == Forecast::Failed,
            pixels: target.pixels().to_vec(),
        })),
        Err(DrawError::Recreate) => Ok(None),
        Err(DrawError::Other(e)) => Err(e.into()),
    }
}

type Inbox = Arc<Mutex<Option<Option<Frame>>>>;

pub const MIN_ZOOM: f32 = 0.6;
pub const MAX_ZOOM: f32 = 2.5;

pub fn zoom(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

// Moving or zooming the widgets ends up in the config so it survives a restart
pub enum Change {
    Moved(Vec<(Kind, [i32; 2])>),
    Zoomed(f32),
    Menu { x: i32, y: i32 },
}

pub fn store_position(config: &mut WidgetsConfig, kind: Kind, position: [i32; 2]) {
    match kind {
        Kind::Calendar => config.calendar_position = Some(position),
        Kind::Weather => config.weather_position = Some(position),
    }
}

fn saved_position(config: &WidgetsConfig, kind: Kind) -> Option<[i32; 2]> {
    match kind {
        Kind::Calendar => config.calendar_position,
        Kind::Weather => config.weather_position,
    }
}

// Unmoved tiles keep the old row layout, starting where the calendar was or below the menu bar
fn default_position(config: &WidgetsConfig, bar_height: f32, index: usize) -> [i32; 2] {
    let [left, top] = config
        .calendar_position
        .unwrap_or([MARGIN as i32, (bar_height + MARGIN) as i32]);
    let step = SIZE * zoom(config.scale) + GAP;
    [left + (index as f32 * step).round() as i32, top]
}

fn tile_pixels(frame: &Frame, index: usize) -> Vec<u8> {
    let tile = frame.height as usize;
    let stride = frame.width as usize * 4;
    let offset = index * tile * 4;
    frame
        .pixels
        .chunks_exact(stride)
        .flat_map(|row| &row[offset..offset + tile * 4])
        .copied()
        .collect()
}

// The shell side only positions the window and shows pixels a helper process drew, so text rendering
// and the HTTP stack never load into the long running shell
pub struct Widgets {
    windows: [(Kind, OwnedWindow); 2],
    shown: Vec<Kind>,
    config: WidgetsConfig,
    bar_height: f32,
    inbox: Inbox,
    busy: bool,
    again: bool,
    failed: bool,
}

impl Widgets {
    pub fn new(config: &Config) -> Result<Self, ShellError> {
        let windows = [
            (Kind::Calendar, sys::create_widget_window(WIDGET_CLASS)?),
            (Kind::Weather, sys::create_widget_window(WIDGET_CLASS)?),
        ];
        let mut widgets = Self {
            windows,
            shown: Vec::new(),
            config: config.widgets.clone(),
            bar_height: 0.0,
            inbox: Arc::new(Mutex::new(None)),
            busy: false,
            again: false,
            failed: false,
        };
        widgets.apply_config(config);
        log::info!("widgets shown");
        Ok(widgets)
    }

    pub fn apply_config(&mut self, config: &Config) {
        self.config = config.widgets.clone();
        self.bar_height = if config.menubar.enabled {
            config.menubar.height as f32
        } else {
            0.0
        };
        for (_, window) in &self.windows {
            window.set_click_through(self.config.locked);
        }
        self.schedule_midnight();
        self.refresh();
    }

    // Timers live on the first window, it exists for as long as the widgets do
    fn timer_window(&self) -> &OwnedWindow {
        &self.windows[0].1
    }

    fn window(&self, kind: Kind) -> &OwnedWindow {
        let (_, window) = self
            .windows
            .iter()
            .find(|(k, _)| *k == kind)
            .unwrap_or(&self.windows[0]);
        window
    }

    // Saves where every shown tile is now, so moving one never shifts the others
    fn positions(&self) -> Vec<(Kind, [i32; 2])> {
        let monitor = sys::primary_monitor();
        let scale = monitor.dpi as f32 / 96.0;
        self.shown
            .iter()
            .map(|&kind| {
                let (x, y) = self.window(kind).position();
                let position = [
                    ((x - monitor.left) as f32 / scale).round() as i32,
                    ((y - monitor.top) as f32 / scale).round() as i32,
                ];
                (kind, position)
            })
            .collect()
    }

    pub fn handle(&mut self, event: Event) -> Option<Change> {
        match event {
            Event::WidgetMoved(_) => {
                let positions = self.positions();
                for &(kind, position) in &positions {
                    store_position(&mut self.config, kind, position);
                }
                return Some(Change::Moved(positions));
            }
            Event::WidgetMenu { x, y } => return Some(Change::Menu { x, y }),
            Event::WidgetZoom(bigger) => {
                let step = if bigger { 0.1 } else { -0.1 };
                let next = zoom(((zoom(self.config.scale) + step) * 10.0).round() / 10.0);
                if next == zoom(self.config.scale) {
                    return None;
                }
                self.config.scale = next;
                return Some(Change::Zoomed(next));
            }
            Event::WidgetTimer(MIDNIGHT_TIMER) => {
                self.schedule_midnight();
                self.refresh();
            }
            Event::WidgetTimer(WEATHER_TIMER) => self.refresh(),
            Event::WidgetsReady => self.take_frame(),
            Event::NetworkChanged if self.failed => self.refresh(),
            Event::DisplayChanged | Event::ThemeChanged => self.refresh(),
            _ => {}
        }
        None
    }

    fn schedule_midnight(&self) {
        let now = sys::local_time();
        let (hour, minute) = now.clock();
        let left = (24 * 60 - (hour * 60 + minute)) * 60_000 - u32::from(now.second) * 1000;
        self.timer_window().set_timer(MIDNIGHT_TIMER, left + 500);
    }

    fn refresh(&mut self) {
        if kinds(&self.config).is_empty() {
            self.show_only(&[]);
            return;
        }
        if self.busy {
            self.again = true;
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let inbox = Arc::clone(&self.inbox);
        self.busy = true;
        let spawned = std::thread::Builder::new()
            .stack_size(64 * 1024)
            .spawn(move || {
                let frame = match Command::new(exe).arg("--widgets").output() {
                    Ok(out) if out.status.success() => Frame::decode(&out.stdout),
                    Ok(out) => {
                        log::warn!(
                            "widget helper: {}",
                            String::from_utf8_lossy(&out.stderr).trim()
                        );
                        None
                    }
                    Err(e) => {
                        log::warn!("widget helper did not start: {e}");
                        None
                    }
                };
                if let Ok(mut slot) = inbox.lock() {
                    *slot = Some(frame);
                }
                sys::notify_widgets_ready();
            });
        if let Err(e) = spawned {
            log::error!("widget helper thread failed: {e}");
            self.busy = false;
        }
    }

    fn take_frame(&mut self) {
        let Some(frame) = self.inbox.lock().ok().and_then(|mut slot| slot.take()) else {
            return;
        };
        self.busy = false;
        if let Some(frame) = &frame {
            self.show(frame);
        }
        if std::mem::take(&mut self.again) {
            self.refresh();
            return;
        }
        let Some(frame) = frame else {
            self.timer_window()
                .set_timer(WEATHER_TIMER, RETRY_AFTER.as_millis() as u32);
            return;
        };
        self.failed = frame.weather_failed;
        if self.config.weather && !self.config.city.trim().is_empty() {
            log::info!(
                "weather {}",
                if frame.weather_failed {
                    "fetch failed"
                } else {
                    "updated"
                }
            );
        }
        let next = if frame.weather_failed {
            RETRY_AFTER
        } else {
            WEATHER_EVERY
        };
        self.timer_window()
            .set_timer(WEATHER_TIMER, next.as_millis() as u32);
        self.show(&frame);
    }

    fn show_only(&mut self, kinds: &[Kind]) {
        for (kind, window) in &self.windows {
            if !kinds.contains(kind) && self.shown.contains(kind) {
                window.hide();
            }
        }
        self.shown.retain(|kind| kinds.contains(kind));
    }

    fn show(&mut self, frame: &Frame) {
        let kinds = kinds(&self.config);
        if frame.height == 0 || frame.width != frame.height * kinds.len() as u32 {
            return;
        }
        self.show_only(&kinds);
        let monitor = sys::primary_monitor();
        let scale = monitor.dpi as f32 / 96.0;
        let tile = frame.height as i32;
        for (index, &kind) in kinds.iter().enumerate() {
            let [left, top] = saved_position(&self.config, kind)
                .unwrap_or_else(|| default_position(&self.config, self.bar_height, index));
            let x = (monitor.left + (left as f32 * scale).round() as i32)
                .clamp(monitor.left, monitor.right - tile);
            let y = (monitor.top + (top as f32 * scale).round() as i32)
                .clamp(monitor.top, monitor.bottom - tile);
            let window = self.window(kind);
            let shown =
                Surface::from_pixels(frame.height, frame.height, &tile_pixels(frame, index))
                    .and_then(|surface| surface.present(window.hwnd(), x, y, 1.0));
            match shown {
                Ok(()) if !self.shown.contains(&kind) => {
                    window.show_bottom();
                    self.shown.push(kind);
                }
                Ok(()) => {}
                Err(e) => log::error!("widget present failed: {e}"),
            }
        }
    }
}

// Widgets use the dark glass style on every wallpaper, like the reference
struct Palette {
    base: Color,
    sheen: [(f32, Color); 2],
    rim: [(f32, Color); 3],
    shadow: Color,
    text: Color,
    weak: Color,
    today: Color,
    on_today: Color,
}

impl Palette {
    fn new(tint: f32) -> Self {
        let white = |a| Color::rgba(1.0, 1.0, 1.0, a);
        Self {
            base: Color::rgba(0.07, 0.07, 0.08, 0.55 + 0.3 * tint.clamp(0.0, 1.0)),
            sheen: [(0.0, white(0.12)), (1.0, white(0.02))],
            rim: [(0.0, white(0.42)), (0.5, white(0.1)), (1.0, white(0.2))],
            shadow: Color::rgba(0.0, 0.0, 0.0, 0.22),
            text: white(0.96),
            weak: white(0.62),
            today: white(0.95),
            on_today: Color::rgba(0.1, 0.1, 0.12, 1.0),
        }
    }
}

struct Painter<'a> {
    canvas: &'a Canvas<'a>,
    factory: &'a Factory,
    fonts: &'a Fonts,
    palette: &'a Palette,
}

impl Painter<'_> {
    fn glass(&self, rect: Rect) {
        let p = self.palette;
        let inset =
            |d: f32| Rect::new(rect.left + d, rect.top + d, rect.right - d, rect.bottom - d);
        self.canvas
            .stroke_rounded_rect(inset(0.5), RADIUS, 1.0, p.shadow);
        self.canvas
            .fill_rounded_rect(inset(1.0), RADIUS - 0.5, p.base);
        self.canvas
            .fill_rounded_rect_gradient(inset(1.0), RADIUS - 0.5, &p.sheen);
        self.canvas
            .stroke_rounded_rect_gradient(inset(1.5), RADIUS - 1.0, 1.0, &p.rim);
    }

    fn calendar(&self, rect: Rect, first_day: u32) {
        let p = self.palette;
        let now = sys::local_time();
        let (year, month, today) = now.date();
        let title = sys::format_date(&LocalTime::on(year, month, 1), "MMMM").to_uppercase();
        let left = rect.left + 14.0;
        self.canvas.text(
            &self.fonts.caption,
            &title,
            Rect::new(left, rect.top + 12.0, rect.right - 14.0, rect.top + 28.0),
            p.text,
        );
        let cell = (rect.width() - 24.0) / 7.0;
        let grid_left = rect.left + 12.0;
        let row = 17.5;
        let mut top = rect.top + 30.0;
        for column in 0..7 {
            // 1 January 2024 was a Monday
            let day = (first_day + column) % 7;
            let name = sys::format_date(&LocalTime::on(2024, 1, 1 + day), "ddd");
            let initial: String = name.chars().take(1).collect::<String>().to_uppercase();
            let x = grid_left + column as f32 * cell;
            self.canvas.text(
                &self.fonts.day,
                &initial,
                Rect::new(x, top, x + cell, top + row),
                p.weak,
            );
        }
        top += row;
        for week in month_grid(year, month, first_day) {
            for (column, day) in week.iter().enumerate() {
                let Some(day) = day else { continue };
                let x = grid_left + column as f32 * cell;
                let cell_rect = Rect::new(x, top, x + cell, top + row);
                let weekend = (first_day + column as u32) % 7 >= 5;
                let (format, color) = if *day == today {
                    let (cx, cy) = cell_rect.center();
                    self.canvas.fill_circle(cx, cy, 8.5, p.today);
                    (&self.fonts.day_bold, p.on_today)
                } else if weekend {
                    (&self.fonts.day_bold, p.weak)
                } else {
                    (&self.fonts.day_bold, p.text)
                };
                self.canvas.text(format, &day.to_string(), cell_rect, color);
            }
            top += row;
        }
    }

    fn line(&self, format: &TextFormat, text: &str, rect: Rect, color: Color) {
        let text = fit(self.factory, format, text, rect.width());
        self.canvas.text(format, &text, rect, color);
    }

    fn weather(&self, rect: Rect, config: &WidgetsConfig, forecast: &Forecast) {
        let p = self.palette;
        let left = rect.left + 16.0;
        let right = rect.right - 14.0;
        let city = if config.city.trim().is_empty() {
            "Weather"
        } else {
            config.city.trim()
        };
        self.line(
            &self.fonts.title,
            city,
            Rect::new(left, rect.top + 12.0, right, rect.top + 34.0),
            p.text,
        );
        let footer = |first: &str, second: &str| {
            self.line(
                &self.fonts.body,
                first,
                Rect::new(left, rect.bottom - 52.0, right, rect.bottom - 34.0),
                p.text,
            );
            self.line(
                &self.fonts.body,
                second,
                Rect::new(left, rect.bottom - 33.0, right, rect.bottom - 15.0),
                p.weak,
            );
        };
        let weather = match forecast {
            Forecast::Ready(weather) => *weather,
            Forecast::Unset => return footer("Choose a city in", "Verre Settings"),
            Forecast::Failed => return footer("Weather", "unavailable"),
        };
        let temperature = format!("{}°", weather.temperature.round() as i32);
        self.canvas.text(
            &self.fonts.big,
            &temperature,
            Rect::new(left - 2.0, rect.top + 32.0, right, rect.top + 86.0),
            p.text,
        );
        let (sky, label) = weather::describe(weather.code);
        let icon = Rect::new(left, rect.bottom - 76.0, left + 22.0, rect.bottom - 54.0);
        self.sky(sky, weather.day, icon);
        let range = format!(
            "H:{}°  L:{}°",
            weather.high.round() as i32,
            weather.low.round() as i32
        );
        footer(label, &range);
    }

    fn sky(&self, sky: Sky, day: bool, rect: Rect) {
        let (cx, cy) = rect.center();
        let white = self.palette.text;
        let sun = Color::rgba(1.0, 0.8, 0.2, 1.0);
        let cloud = |dx: f32, dy: f32| {
            self.canvas
                .fill_circle(cx - 4.0 + dx, cy + 1.0 + dy, 5.0, white);
            self.canvas
                .fill_circle(cx + 2.0 + dx, cy - 2.0 + dy, 6.5, white);
            self.canvas.fill_rounded_rect(
                Rect::new(cx - 9.0 + dx, cy + 1.0 + dy, cx + 10.0 + dx, cy + 6.0 + dy),
                2.5,
                white,
            );
        };
        let drops = |color: Color, snow: bool| {
            for i in 0..3 {
                let x = cx - 5.0 + i as f32 * 5.0;
                if snow {
                    self.canvas.fill_circle(x, cy + 10.0, 1.3, color);
                } else {
                    self.canvas
                        .polyline(&[(x + 1.0, cy + 8.0), (x - 1.0, cy + 12.0)], 1.5, color);
                }
            }
        };
        match sky {
            Sky::Clear if !day => self.canvas.text(&self.fonts.icon, "\u{E708}", rect, white),
            Sky::Clear => {
                self.canvas.fill_circle(cx, cy, 5.0, sun);
                for i in 0..8 {
                    let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                    let (s, c) = angle.sin_cos();
                    self.canvas.polyline(
                        &[(cx + c * 7.5, cy + s * 7.5), (cx + c * 10.0, cy + s * 10.0)],
                        1.5,
                        sun,
                    );
                }
            }
            Sky::PartlyCloudy => {
                if day {
                    self.canvas.fill_circle(cx + 4.0, cy - 4.0, 5.5, sun);
                }
                cloud(-1.0, 2.0);
            }
            Sky::Cloudy => cloud(0.0, 0.0),
            Sky::Fog => {
                for i in 0..3 {
                    let y = cy - 5.0 + i as f32 * 5.0;
                    self.canvas
                        .polyline(&[(cx - 9.0, y), (cx + 9.0, y)], 1.8, white);
                }
            }
            Sky::Rain => {
                cloud(0.0, -3.0);
                drops(Color::rgba(0.45, 0.75, 1.0, 1.0), false);
            }
            Sky::Snow => {
                cloud(0.0, -3.0);
                drops(white, true);
            }
            Sky::Storm => {
                cloud(0.0, -3.0);
                self.canvas.polyline(
                    &[
                        (cx + 1.0, cy + 5.0),
                        (cx - 2.0, cy + 9.0),
                        (cx + 2.0, cy + 9.0),
                        (cx - 1.0, cy + 13.0),
                    ],
                    1.5,
                    sun,
                );
            }
        }
    }
}

fn fit(factory: &Factory, format: &TextFormat, text: &str, width: f32) -> String {
    if factory.text_width(format, text) <= width {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while chars.pop().is_some() {
        let candidate = format!("{}\u{2026}", chars.iter().collect::<String>().trim_end());
        if factory.text_width(format, &candidate) <= width {
            return candidate;
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_survive_the_pipe() {
        let frame = Frame {
            width: 2,
            height: 1,
            weather_failed: true,
            pixels: vec![1, 2, 3, 4, 5, 6, 7, 8],
        };
        assert_eq!(Frame::decode(&frame.encode()), Some(frame));
        assert_eq!(Frame::decode(b"VWF1"), None);
        assert_eq!(Frame::decode(b"nope"), None);
    }

    #[test]
    fn splits_frame_into_tiles() {
        let pixels: Vec<u8> = (0..4 * 2 * 4).map(|i| i as u8).collect();
        let frame = Frame {
            width: 4,
            height: 2,
            weather_failed: false,
            pixels,
        };
        assert_eq!(
            tile_pixels(&frame, 0),
            [0, 1, 2, 3, 4, 5, 6, 7, 16, 17, 18, 19, 20, 21, 22, 23]
        );
        assert_eq!(tile_pixels(&frame, 1)[..4], [8, 9, 10, 11]);
    }

    #[test]
    fn unmoved_tiles_keep_the_row_layout() {
        let mut config = WidgetsConfig::default();
        assert_eq!(default_position(&config, 30.0, 0), [20, 50]);
        assert_eq!(default_position(&config, 30.0, 1), [202, 50]);
        config.calendar_position = Some([100, 200]);
        assert_eq!(default_position(&config, 30.0, 1), [282, 200]);
    }

    #[test]
    fn knows_month_lengths() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2026, 12), 31);
        assert_eq!(days_in_month(2026, 11), 30);
    }

    #[test]
    fn computes_weekdays() {
        assert_eq!(weekday(2024, 1, 1), 0);
        assert_eq!(weekday(2026, 12, 20), 6);
        assert_eq!(weekday(2000, 2, 29), 1);
    }

    #[test]
    fn lays_out_december_2026_from_monday() {
        let grid = month_grid(2026, 12, 0);
        assert_eq!(grid.len(), 5);
        assert_eq!(
            grid[0],
            [None, Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]
        );
        assert_eq!(grid[4][3], Some(31));
        assert_eq!(grid[4][4], None);
    }

    #[test]
    fn lays_out_from_sunday() {
        let grid = month_grid(2026, 9, 6);
        assert_eq!(grid[0][2], Some(1));
        assert_eq!(grid.last().unwrap()[3], Some(30));
    }
}
