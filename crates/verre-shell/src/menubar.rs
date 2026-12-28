use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;

use verre_core::config::{Appearance, Config, MenuBar as MenuBarConfig};
use verre_core::theme;
use verre_render::d2d::{
    Align, Canvas, Color, DrawError, Factory, LayeredTarget, Rect, TextFormat,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};

use crate::control_center::Status;
use crate::sys::{self, Event, MenuItem, Monitor, MouseBattery, Network};
use crate::ShellError;

const BAR_CLASS: &str = "VerreMenuBar";
const TEXT_FONTS: [&str; 2] = ["Segoe UI Variable Text", "Segoe UI"];
const ICON_FONTS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];
const TEXT_SIZE: f32 = 13.0;
const ICON_SIZE: f32 = 14.0;
const ITEM_PADDING: f32 = 8.0;
const ICON_WIDTH: f32 = 30.0;
const HIDE_DELAY_MS: u32 = 350;
const REVEAL_DELAY_MS: u32 = 250;
const MOUSE_GLYPH: &str = "\u{E962}";
const MOUSE_MINUTES: u32 = 5;
// Leaves the caption buttons of maximised windows free, wider than three Windows 11 buttons
const CORNER: f32 = 150.0;

const MENU_ABOUT: u32 = 1;
const MENU_SETTINGS: u32 = 2;
const MENU_SLEEP: u32 = 3;
const MENU_RESTART: u32 = 4;
const MENU_SHUTDOWN: u32 = 5;
const MENU_LOCK: u32 = 6;
const MENU_LOG_OUT: u32 = 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    Logo,
    App,
    Wifi,
    Battery,
    MouseBattery,
    Volume,
    ControlCenter,
    Tray,
    Clock,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    OpenSettings,
    ControlCenter,
    Status(Status, i32),
    Tray(i32),
}

struct Fonts {
    text: TextFormat,
    bold: TextFormat,
    icons: TextFormat,
}

impl Fonts {
    fn new(factory: &Factory, scale: f32) -> Result<Self, ShellError> {
        let pick = |names: [&'static str; 2]| {
            names
                .into_iter()
                .find(|name| factory.has_font(name))
                .unwrap_or(names[1])
        };
        let text_font = pick(TEXT_FONTS);
        let icon_font = pick(ICON_FONTS);
        Ok(Self {
            text: factory.text_format(text_font, TEXT_SIZE * scale, 400, Align::Center)?,
            bold: factory.text_format(text_font, TEXT_SIZE * scale, 700, Align::Center)?,
            icons: factory.text_format(icon_font, ICON_SIZE * scale, 400, Align::Center)?,
        })
    }
}

struct Palette {
    text: Color,
    shadow: Option<Color>,
    background: Color,
    warning: Color,
    charging: Color,
}

impl Palette {
    fn new(dark: bool, transparent: bool, tint: f32) -> Self {
        let (text, base) = if dark {
            (
                Color::rgba(1.0, 1.0, 1.0, 0.92),
                Color::rgba(0.08, 0.08, 0.08, 1.0),
            )
        } else {
            (
                Color::rgba(0.0, 0.0, 0.0, 0.88),
                Color::rgba(0.97, 0.97, 0.97, 1.0),
            )
        };
        Self {
            text,
            // Text sits straight on the wallpaper, a soft shadow keeps it readable
            shadow: transparent.then(|| {
                if dark {
                    Color::rgba(0.0, 0.0, 0.0, 0.35)
                } else {
                    Color::rgba(1.0, 1.0, 1.0, 0.45)
                }
            }),
            // Fully see-through still needs a trace of alpha so clicks are not passed on
            background: if transparent {
                Color::rgba(0.0, 0.0, 0.0, 0.01)
            } else {
                base.with_alpha(0.55 + tint.clamp(0.0, 1.0) * 0.4)
            },
            warning: Color::rgba(0.92, 0.26, 0.24, 1.0),
            charging: Color::rgba(0.25, 0.78, 0.38, 1.0),
        }
    }
}

pub fn clock_patterns(config: &MenuBarConfig) -> (Option<&'static str>, &'static str) {
    let date = match (config.show_weekday, config.show_date) {
        (true, true) => Some("ddd d MMM"),
        (true, false) => Some("ddd"),
        (false, true) => Some("d MMM"),
        (false, false) => None,
    };
    (date, if config.clock_24h { "HH:mm" } else { "h:mm tt" })
}

const IGNORED_CLASSES: [&str; 4] = [
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
];

pub fn app_name(window: &sys::ForegroundWindow, description: Option<&str>) -> Option<String> {
    if window.class == "Progman" || window.class == "WorkerW" {
        return Some("Desktop".into());
    }
    if IGNORED_CLASSES.contains(&window.class.as_str()) {
        return None;
    }
    let stem = window
        .path
        .as_ref()
        .and_then(|p| p.file_stem())
        .map(|s| s.to_string_lossy().into_owned());
    // UWP apps are hosted by ApplicationFrameHost, their title is the app name
    if stem
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("ApplicationFrameHost"))
        && !window.title.is_empty()
    {
        return Some(window.title.clone());
    }
    description.map(str::to_owned).or(stem)
}

fn wifi_glyph(network: Network) -> (&'static str, bool) {
    match network {
        Network::Offline => ("\u{E701}", false),
        Network::Wired => ("\u{E839}", true),
        Network::Wifi { bars: 0..=1 } => ("\u{E872}", true),
        Network::Wifi { bars: 2 } => ("\u{E873}", true),
        Network::Wifi { bars: 3 } => ("\u{E874}", true),
        Network::Wifi { .. } => ("\u{E701}", true),
    }
}

fn volume_glyph(volume: sys::Volume) -> &'static str {
    match volume.level {
        _ if volume.muted => "\u{E74F}",
        l if l <= 0.0 => "\u{E992}",
        l if l < 0.34 => "\u{E993}",
        l if l < 0.67 => "\u{E994}",
        _ => "\u{E995}",
    }
}

// One bar window per display, all showing the same items
struct Screen {
    window: sys::BarWindow,
    monitor: Monitor,
    size: (u32, u32),
    origin: (i32, i32),
    target: Option<LayeredTarget>,
    strip: Option<LayeredTarget>,
    hits: Vec<(Item, Rect)>,
}

impl Screen {
    fn new(window: sys::BarWindow) -> Self {
        Self {
            window,
            monitor: sys::primary_monitor(),
            size: (0, 0),
            origin: (0, 0),
            target: None,
            strip: None,
            hits: Vec::new(),
        }
    }

    fn scale(&self) -> f32 {
        self.monitor.dpi as f32 / 96.0
    }

    fn hwnd(&self) -> isize {
        self.window.window().hwnd().0 as isize
    }

    // A hiding bar reserves no space and is shown over the windows
    fn place(&mut self, monitor: Monitor, height: f32, reserve: bool) {
        self.monitor = monitor;
        let pixels = (height * self.scale()).round() as i32;
        let rc = self
            .window
            .place(&monitor, if reserve { pixels } else { 0 });
        self.size = ((rc.right - rc.left).max(1) as u32, pixels.max(1) as u32);
        self.origin = (rc.left, rc.top);
        if self.target.as_ref().is_some_and(|t| t.size() != self.size) {
            self.target = None;
        }
    }
}

pub struct MenuBar {
    screens: Vec<Screen>,
    fonts: Fonts,
    factory: Rc<Factory>,
    audio: Option<sys::Audio>,
    _network_watcher: Option<sys::NetworkWatcher>,
    _power: sys::PowerNotifications,
    _hook: sys::ForegroundHook,
    config: MenuBarConfig,
    appearance: Appearance,
    dark: bool,
    revealed: bool,
    app_name: String,
    clock: String,
    network: Network,
    battery: Option<sys::Battery>,
    mouse: Option<sys::Battery>,
    mouse_wait: u32,
    volume: Option<sys::Volume>,
    descriptions: HashMap<PathBuf, Option<String>>,
}

impl MenuBar {
    pub fn new(config: &Config) -> Result<Self, ShellError> {
        let window = sys::BarWindow::create(BAR_CLASS)?;
        let factory = Factory::shared()?;
        let fonts = Fonts::new(&factory, config.appearance.font_scale)?;
        let audio = sys::Audio::new()
            .inspect_err(|e| log::warn!("audio unavailable: {e}"))
            .ok();
        let network_watcher = sys::NetworkWatcher::start()
            .inspect_err(|e| log::warn!("network status unavailable: {e}"))
            .ok();
        let mut bar = Self {
            _power: sys::PowerNotifications::register(window.window().hwnd()),
            screens: vec![Screen::new(window)],
            fonts,
            factory,
            volume: audio.as_ref().and_then(sys::Audio::volume),
            audio,
            _network_watcher: network_watcher,
            _hook: sys::ForegroundHook::install(),
            config: config.menubar.clone(),
            appearance: config.appearance.clone(),
            dark: theme::is_dark(config.appearance.theme),
            revealed: false,
            app_name: String::new(),
            clock: String::new(),
            network: sys::network(),
            battery: sys::battery(),
            mouse: None,
            mouse_wait: 0,
            descriptions: HashMap::new(),
        };
        bar.update_foreground();
        bar.update_clock();
        bar.update_mouse();
        bar.place();
        log::info!("menu bar shown");
        Ok(bar)
    }

    pub fn apply_config(&mut self, config: &Config) -> Result<(), ShellError> {
        if config.appearance.font_scale != self.appearance.font_scale {
            self.fonts = Fonts::new(&self.factory, config.appearance.font_scale)?;
        }
        let height_changed = config.menubar.height != self.config.height
            || config.menubar.all_displays != self.config.all_displays
            || config.menubar.auto_hide != self.config.auto_hide;
        self.config = config.menubar.clone();
        self.appearance = config.appearance.clone();
        self.dark = theme::is_dark(self.appearance.theme);
        self.update_clock();
        self.mouse_wait = 0;
        self.update_mouse();
        if height_changed {
            self.place();
        }
        self.paint();
        Ok(())
    }

    fn place(&mut self) {
        let mut monitors = sys::monitors();
        if !self.config.all_displays {
            monitors.truncate(1);
        }
        let before = self.screens.len();
        self.screens.truncate(monitors.len().max(1));
        while self.screens.len() < monitors.len() {
            match sys::BarWindow::create(BAR_CLASS) {
                Ok(window) => self.screens.push(Screen::new(window)),
                Err(e) => {
                    log::error!("failed to create menu bar window: {e}");
                    break;
                }
            }
        }
        if self.screens.len() != before {
            log::info!("menu bar on {} displays", self.screens.len());
        }
        let height = self.config.height.max(16) as f32;
        let reserve = !self.config.auto_hide;
        for (screen, monitor) in self.screens.iter_mut().zip(monitors) {
            screen.place(monitor, height, reserve);
        }
        self.paint();
    }

    fn update_foreground(&mut self) {
        let Some(window) = sys::foreground_window() else {
            return;
        };
        if window.pid == std::process::id() {
            return;
        }
        let description = window.path.as_ref().and_then(|path| {
            self.descriptions
                .entry(path.clone())
                .or_insert_with(|| sys::file_description(path))
                .clone()
        });
        if let Some(name) = app_name(&window, description.as_deref()) {
            if name != self.app_name {
                log::info!("foreground app: {name}");
                self.app_name = name;
                self.paint();
            }
        }
    }

    fn update_clock(&mut self) {
        let now = sys::local_time();
        let (date, time) = clock_patterns(&self.config);
        let time = sys::format_time(&now, time);
        self.clock = match date {
            Some(pattern) => format!("{}  {time}", sys::format_date(&now, pattern)),
            None => time,
        };
        let elapsed = u32::from(now.second) * 1000 + u32::from(now.millis);
        self.screens[0]
            .window
            .window()
            .set_timer(sys::CLOCK_TIMER, 60_000u32.saturating_sub(elapsed) + 20);
        self.paint();
    }

    // Runs with the clock, so the mouse costs no wakeup of its own
    fn update_mouse(&mut self) {
        if !self.config.show_mouse_battery {
            return;
        }
        if self.mouse_wait == 0 {
            self.mouse_wait = MOUSE_MINUTES;
            sys::read_mouse_battery();
        }
        self.mouse_wait -= 1;
    }

    fn mouse_changed(&mut self, state: MouseBattery) {
        let mouse = match state {
            MouseBattery::Missing => None,
            MouseBattery::Level(battery) => Some(battery),
            // Keep the last level while the mouse sleeps and ask again with the next minute
            MouseBattery::Asleep => {
                self.mouse_wait = 0;
                self.mouse
            }
        };
        if mouse != self.mouse {
            self.mouse = mouse;
            self.paint();
        }
    }

    pub fn handle(&mut self, event: Event, owner: HWND) -> Option<Action> {
        match event {
            Event::BarPaint => self.paint(),
            Event::BarClick { bar, x, y } => return self.click(bar, x, y, owner),
            Event::BarAppBar {
                bar,
                notification,
                flag,
            } => match notification {
                ABN_POSCHANGED if !sys::hold_placement() => self.place(),
                ABN_FULLSCREENAPP => {
                    if let Some(screen) = self.screens.iter().find(|s| s.hwnd() == bar) {
                        // Explorer tells every bar, only the display with the full screen app steps back
                        let covered =
                            flag && sys::foreground_monitor().is_none_or(|m| m == screen.monitor);
                        screen.window.set_topmost(!covered);
                    }
                }
                _ => {}
            },
            Event::BarDpiChanged | Event::DisplayChanged => self.place(),
            Event::ThemeChanged => {
                self.dark = theme::is_dark(self.appearance.theme);
                self.paint();
            }
            Event::ClockTick => {
                self.update_clock();
                self.update_mouse();
            }
            Event::MouseBattery(state) => self.mouse_changed(state),
            Event::BarHover(inside) if self.config.auto_hide => {
                let timer_window = self.screens[0].window.window();
                match (inside, self.revealed) {
                    (true, true) => timer_window.kill_timer(sys::BAR_HIDE_TIMER),
                    (true, false) => timer_window.set_timer(sys::BAR_REVEAL_TIMER, REVEAL_DELAY_MS),
                    (false, true) => timer_window.set_timer(sys::BAR_HIDE_TIMER, HIDE_DELAY_MS),
                    (false, false) => timer_window.kill_timer(sys::BAR_REVEAL_TIMER),
                }
            }
            Event::BarReveal => {
                let timer_window = self.screens[0].window.window();
                timer_window.kill_timer(sys::BAR_REVEAL_TIMER);
                if self.revealed || !self.config.auto_hide {
                    return None;
                }
                let (x, y) = sys::cursor_point();
                let resting = self.screens.iter().any(|s| {
                    let m = &s.monitor;
                    x >= m.left && x < m.right && y <= m.top + 1
                });
                // Dragging a window to the top must not pull the bar over it
                if resting && sys::mouse_buttons_down() {
                    timer_window.set_timer(sys::BAR_REVEAL_TIMER, REVEAL_DELAY_MS);
                } else if resting {
                    self.revealed = true;
                    self.paint();
                }
            }
            Event::BarHide => {
                self.screens[0]
                    .window
                    .window()
                    .kill_timer(sys::BAR_HIDE_TIMER);
                if self.revealed {
                    self.revealed = false;
                    self.paint();
                }
            }
            Event::PowerChanged => {
                self.battery = sys::battery();
                self.paint();
            }
            Event::Foreground => self.update_foreground(),
            Event::NetworkChanged => {
                self.network = sys::network();
                self.paint();
            }
            Event::VolumeChanged => {
                self.volume = self.audio.as_ref().and_then(sys::Audio::volume);
                self.paint();
            }
            Event::AudioDeviceChanged => {
                if let Some(audio) = &mut self.audio {
                    audio.reconnect();
                }
                self.volume = self.audio.as_ref().and_then(sys::Audio::volume);
                self.paint();
            }
            _ => {}
        }
        None
    }

    fn layout(&self, screen: &Screen) -> Vec<(Item, Rect)> {
        let height = self.config.height as f32;
        let width = screen.size.0 as f32 / screen.scale();
        let row = |left: f32, right: f32| Rect::new(left, 0.0, right, height);
        let text_width = |format: &TextFormat, text: &str| {
            self.factory.text_width(format, text) + ITEM_PADDING * 2.0
        };

        let mut items = vec![(Item::Logo, row(6.0, 6.0 + height + 6.0))];
        let app_left = items[0].1.right;
        items.push((
            Item::App,
            row(
                app_left,
                app_left + text_width(&self.fonts.bold, &self.app_name),
            ),
        ));

        let mut right = width - 6.0;
        let mut push_right = |item: Item, w: f32, items: &mut Vec<(Item, Rect)>| {
            items.push((item, row(right - w, right)));
            right -= w;
        };
        if self.config.show_clock {
            push_right(
                Item::Clock,
                text_width(&self.fonts.text, &self.clock),
                &mut items,
            );
        }
        if self.config.show_control_center {
            push_right(Item::ControlCenter, ICON_WIDTH, &mut items);
        }
        if self.config.show_volume && self.volume.is_some() {
            push_right(Item::Volume, ICON_WIDTH, &mut items);
        }
        if let Some(battery) = self.battery.filter(|_| self.config.show_battery) {
            let label = format!("{}%", battery.percent);
            push_right(
                Item::Battery,
                self.factory.text_width(&self.fonts.text, &label) + 40.0,
                &mut items,
            );
        }
        if let Some(mouse) = self.mouse.filter(|_| self.config.show_mouse_battery) {
            let label = format!("{}%", mouse.percent);
            push_right(
                Item::MouseBattery,
                self.factory.text_width(&self.fonts.text, &label) + ICON_WIDTH,
                &mut items,
            );
        }
        if self.config.show_wifi {
            push_right(Item::Wifi, ICON_WIDTH, &mut items);
        }
        if self.config.show_tray {
            push_right(Item::Tray, ICON_WIDTH, &mut items);
        }
        items
    }

    fn paint(&mut self) {
        if self.config.auto_hide && !self.revealed {
            self.paint_strips();
            return;
        }
        for screen in &mut self.screens {
            if screen.target.is_none() && screen.size.0 > 0 {
                match self
                    .factory
                    .layered(screen.size.0, screen.size.1, screen.monitor.dpi as f32)
                {
                    Ok(target) => screen.target = Some(target),
                    Err(e) => log::error!("failed to create menu bar surface: {e}"),
                }
            }
        }
        let mut outcomes = Vec::with_capacity(self.screens.len());
        for screen in &self.screens {
            let items = self.layout(screen);
            let Some(target) = &screen.target else {
                outcomes.push((items, false));
                continue;
            };
            // A bar that slides in over a window gets glass, on the bare desktop it stays see-through
            let covered = self.config.auto_hide
                && sys::window_under(RECT {
                    left: screen.origin.0,
                    top: screen.origin.1,
                    right: screen.origin.0 + screen.size.0 as i32,
                    bottom: screen.origin.1 + screen.size.1 as i32,
                });
            let palette = Palette::new(
                self.dark,
                self.config.transparent && !covered,
                self.appearance.tint_opacity,
            );
            let scale = screen.scale();
            let full = Rect::new(
                0.0,
                0.0,
                screen.size.0 as f32 / scale,
                screen.size.1 as f32 / scale,
            );
            let result = target.draw(&self.factory, |canvas| {
                canvas.fill_rounded_rect(full, 0.0, palette.background);
                for (item, rect) in &items {
                    self.draw_item(canvas, *item, *rect, &palette);
                }
            });
            let recreate = match result {
                Ok(()) => {
                    let hwnd = screen.window.window().hwnd();
                    if let Err(e) = target.present(hwnd, screen.origin.0, screen.origin.1) {
                        log::error!("menu bar present failed: {e}");
                    }
                    false
                }
                Err(DrawError::Recreate) => true,
                Err(DrawError::Other(e)) => {
                    log::error!("menu bar draw failed: {e}");
                    false
                }
            };
            outcomes.push((items, recreate));
        }
        for (screen, (items, recreate)) in self.screens.iter_mut().zip(outcomes) {
            screen.hits = items;
            if recreate {
                screen.target = None;
            }
        }
    }

    // Hidden bars shrink to a one pixel line along the top edge that only catches the mouse, minus the corner
    fn paint_strips(&mut self) {
        for screen in &mut self.screens {
            if screen.size.0 <= 1 {
                continue;
            }
            let corner = (CORNER * screen.scale()).round() as u32;
            let width = screen.size.0.saturating_sub(corner).max(1);
            if screen.strip.as_ref().is_some_and(|s| s.size().0 != width) {
                screen.strip = None;
            }
            if screen.strip.is_none() {
                match self.factory.layered(width, 1, screen.monitor.dpi as f32) {
                    Ok(strip) => screen.strip = Some(strip),
                    Err(e) => {
                        log::error!("failed to create menu bar strip: {e}");
                        continue;
                    }
                }
            }
            let Some(strip) = &screen.strip else { continue };
            let full = Rect::new(0.0, 0.0, width as f32, 1.0);
            let drawn = strip.draw(&self.factory, |canvas| {
                canvas.fill_rounded_rect(full, 0.0, Color::rgba(0.0, 0.0, 0.0, 0.01));
            });
            if drawn.is_ok() {
                let hwnd = screen.window.window().hwnd();
                if let Err(e) = strip.present(hwnd, screen.origin.0, screen.origin.1) {
                    log::error!("menu bar strip present failed: {e}");
                }
            }
            screen.hits.clear();
        }
    }

    fn draw_item(&self, canvas: &Canvas, item: Item, rect: Rect, palette: &Palette) {
        let (cx, cy) = rect.center();
        match item {
            Item::Logo => {
                let s = rect.bottom * 0.4;
                canvas.polyline(
                    &[
                        (cx - s * 0.45, cy - s * 0.4),
                        (cx, cy + s * 0.45),
                        (cx + s * 0.45, cy - s * 0.4),
                    ],
                    2.0,
                    palette.text,
                );
            }
            Item::App => shadowed(canvas, &self.fonts.bold, &self.app_name, rect, palette),
            Item::Clock => shadowed(canvas, &self.fonts.text, &self.clock, rect, palette),
            Item::Wifi => {
                let (glyph, online) = wifi_glyph(self.network);
                let alpha = if online { 1.0 } else { 0.35 };
                canvas.text(
                    &self.fonts.icons,
                    glyph,
                    rect,
                    palette.text.with_alpha(alpha),
                );
            }
            Item::Volume => {
                if let Some(volume) = self.volume {
                    canvas.text(&self.fonts.icons, volume_glyph(volume), rect, palette.text);
                }
            }
            Item::Battery => {
                if let Some(battery) = self.battery {
                    self.draw_battery(canvas, rect, battery, palette);
                }
            }
            Item::MouseBattery => {
                if let Some(mouse) = self.mouse {
                    let color = match mouse {
                        _ if mouse.charging => palette.charging,
                        _ if mouse.percent <= 20 => palette.warning,
                        _ => palette.text,
                    };
                    let split = rect.left + ICON_WIDTH - ITEM_PADDING;
                    let icon = Rect::new(rect.left, rect.top, split, rect.bottom);
                    canvas.text(&self.fonts.icons, MOUSE_GLYPH, icon, color);
                    let label = Rect::new(split, rect.top, rect.right - ITEM_PADDING, rect.bottom);
                    let text = format!("{}%", mouse.percent);
                    shadowed(canvas, &self.fonts.text, &text, label, palette);
                }
            }
            Item::Tray => {
                let s = 3.5;
                canvas.polyline(
                    &[
                        (cx - s, cy - s * 0.5),
                        (cx, cy + s * 0.5),
                        (cx + s, cy - s * 0.5),
                    ],
                    1.5,
                    palette.text,
                );
            }
            Item::ControlCenter => {
                let color = palette.text;
                for (dy, knob_dx) in [(-3.5, 3.5), (3.5, -3.5)] {
                    let pill = Rect::new(cx - 7.0, cy + dy - 2.5, cx + 7.0, cy + dy + 2.5);
                    canvas.stroke_rounded_rect(pill, 2.5, 1.2, color);
                    canvas.fill_circle(cx + knob_dx, cy + dy, 2.0, color);
                }
            }
        }
    }

    fn draw_battery(&self, canvas: &Canvas, rect: Rect, battery: sys::Battery, palette: &Palette) {
        let label = format!("{}%", battery.percent);
        let body_right = rect.right - ITEM_PADDING - 2.0;
        let body = Rect::new(
            body_right - 22.0,
            rect.center().1 - 5.5,
            body_right,
            rect.center().1 + 5.5,
        );
        canvas.text(
            &self.fonts.text,
            &label,
            Rect::new(rect.left, rect.top, body.left - 2.0, rect.bottom),
            palette.text,
        );
        canvas.stroke_rounded_rect(body, 3.0, 1.0, palette.text.with_alpha(0.6));
        canvas.fill_rounded_rect(
            Rect::new(
                body.right + 1.0,
                body.top + 3.5,
                body.right + 2.5,
                body.bottom - 3.5,
            ),
            0.75,
            palette.text.with_alpha(0.6),
        );
        let fill = match battery {
            _ if battery.charging => palette.charging,
            _ if battery.percent <= 20 => palette.warning,
            _ => palette.text,
        };
        let inner = Rect::new(
            body.left + 2.0,
            body.top + 2.0,
            body.right - 2.0,
            body.bottom - 2.0,
        );
        let level = f32::from(battery.percent.max(5)) / 100.0;
        canvas.fill_rounded_rect(
            Rect::new(
                inner.left,
                inner.top,
                inner.left + inner.width() * level,
                inner.bottom,
            ),
            1.5,
            fill,
        );
    }

    fn click(&mut self, bar: isize, x: i32, y: i32, owner: HWND) -> Option<Action> {
        let screen = self.screens.iter().find(|s| s.hwnd() == bar)?;
        let scale = screen.scale();
        let (x, y) = (x as f32 / scale, y as f32 / scale);
        let (item, rect) = *screen.hits.iter().find(|(_, r)| r.contains(x, y))?;
        match item {
            Item::Logo => {
                let screen_x = screen.origin.0 + (rect.left * scale) as i32;
                let screen_y = screen.origin.1 + screen.size.1 as i32;
                return self.logo_menu(owner, screen_x, screen_y);
            }
            Item::Clock => sys::press_win_with('N'),
            Item::Wifi | Item::Battery | Item::Volume if self.config.status_menus => {
                let anchor = screen.origin.0 + (rect.center().0 * scale) as i32;
                let status = match item {
                    Item::Wifi => Status::Network,
                    Item::Battery => Status::Battery,
                    _ => Status::Sound,
                };
                return Some(Action::Status(status, anchor));
            }
            Item::Wifi | Item::Battery | Item::Volume | Item::ControlCenter => {
                return Some(Action::ControlCenter)
            }
            Item::Tray => {
                return Some(Action::Tray(
                    screen.origin.0 + (rect.center().0 * scale) as i32,
                ))
            }
            Item::App | Item::MouseBattery => {}
        }
        None
    }

    fn logo_menu(&self, owner: HWND, x: i32, y: i32) -> Option<Action> {
        let action = |id, label| MenuItem::Action {
            id,
            label,
            checked: false,
        };
        let items = [
            action(MENU_ABOUT, "About this PC"),
            action(MENU_SETTINGS, "Verre Settings..."),
            MenuItem::Separator,
            action(MENU_SLEEP, "Sleep"),
            action(MENU_RESTART, "Restart..."),
            action(MENU_SHUTDOWN, "Shut Down..."),
            MenuItem::Separator,
            action(MENU_LOCK, "Lock Screen"),
            action(MENU_LOG_OUT, "Log Out..."),
        ];
        let choice = sys::popup_menu(owner, x, y, &items, None, false)
            .inspect_err(|e| log::error!("logo menu failed: {e}"))
            .ok()
            .flatten()?;
        match choice {
            MENU_ABOUT => sys::shell_open("ms-settings:about"),
            MENU_SETTINGS => return Some(Action::OpenSettings),
            MENU_SLEEP => {
                if !sys::sleep() {
                    log::error!("sleep request failed");
                }
            }
            MENU_RESTART if sys::confirm(owner, "Restart the computer now?") => {
                run_shutdown(&["/r", "/t", "0"]);
            }
            MENU_SHUTDOWN if sys::confirm(owner, "Shut down the computer now?") => {
                run_shutdown(&["/s", "/hybrid", "/t", "0"]);
            }
            MENU_LOCK => {
                if let Err(e) = sys::lock() {
                    log::error!("lock failed: {e}");
                }
            }
            MENU_LOG_OUT if sys::confirm(owner, "Log out now?") => {
                if let Err(e) = sys::log_out() {
                    log::error!("log out failed: {e}");
                }
            }
            _ => {}
        }
        None
    }
}

fn shadowed(canvas: &Canvas, format: &TextFormat, text: &str, rect: Rect, palette: &Palette) {
    if let Some(shadow) = palette.shadow {
        let offset = Rect::new(rect.left, rect.top + 1.0, rect.right, rect.bottom + 1.0);
        canvas.text(format, text, offset, shadow);
    }
    canvas.text(format, text, rect, palette.text);
}

fn run_shutdown(args: &[&str]) {
    if let Err(e) = Command::new("shutdown.exe").args(args).spawn() {
        log::error!("shutdown.exe failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(class: &str, path: &str, title: &str) -> sys::ForegroundWindow {
        sys::ForegroundWindow {
            pid: 1,
            class: class.into(),
            title: title.into(),
            path: Some(path.into()),
        }
    }

    #[test]
    fn app_name_prefers_description() {
        let w = window("Notepad", r"C:\Windows\notepad.exe", "Untitled");
        assert_eq!(app_name(&w, Some("Notepad")).as_deref(), Some("Notepad"));
        assert_eq!(app_name(&w, None).as_deref(), Some("notepad"));
    }

    #[test]
    fn app_name_special_windows() {
        let desktop = window("Progman", r"C:\Windows\explorer.exe", "");
        assert_eq!(app_name(&desktop, None).as_deref(), Some("Desktop"));
        let taskbar = window("Shell_TrayWnd", r"C:\Windows\explorer.exe", "");
        assert_eq!(app_name(&taskbar, None), None);
        let uwp = window(
            "ApplicationFrameWindow",
            r"C:\Windows\System32\ApplicationFrameHost.exe",
            "Calculator",
        );
        assert_eq!(
            app_name(&uwp, Some("Application Frame Host")).as_deref(),
            Some("Calculator")
        );
    }

    #[test]
    fn clock_patterns_follow_config() {
        let mut config = MenuBarConfig::default();
        assert_eq!(clock_patterns(&config), (Some("ddd d MMM"), "HH:mm"));
        config.show_date = false;
        assert_eq!(clock_patterns(&config), (Some("ddd"), "HH:mm"));
        config.show_date = true;
        config.clock_24h = false;
        assert_eq!(clock_patterns(&config), (Some("ddd d MMM"), "h:mm tt"));
        config.show_weekday = false;
        config.show_date = false;
        assert_eq!(clock_patterns(&config).0, None);
    }
}
