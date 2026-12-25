use std::rc::Rc;
use std::time::{Duration, Instant};

use verre_core::config::{Appearance, Config, ControlCenter as ControlCenterConfig};
use verre_core::theme;
use verre_render::d2d::{
    Align, Canvas, Color, DrawError, Factory, LayeredTarget, Rect, TextFormat,
};

use crate::sys::{self, Event, Input, Monitor, NowPlaying, OwnedWindow};
use crate::ShellError;

const PANEL_CLASS: &str = "VerreControlCenter";
const TEXT_FONTS: [&str; 2] = ["Segoe UI Variable Text", "Segoe UI"];
const ICON_FONTS: [&str; 2] = ["Segoe Fluent Icons", "Segoe MDL2 Assets"];
const COLUMNS: usize = 4;
const UNIT: f32 = 70.0;
const GAP: f32 = 10.0;
const PAD: f32 = 12.0;
const EDGE: f32 = 8.0;
const DROP: f32 = 6.0;
const VK_ESCAPE: u32 = 0x1b;
const OPEN_TIMER: usize = 1;
const FRAME_MS: u32 = 15;
const OPEN_TIME: Duration = Duration::from_millis(180);
// A click on the menu bar button first takes focus away, which already closed the panel
const REOPEN_GUARD: Duration = Duration::from_millis(300);

// A menu bar status icon opens the panel with only its own tiles
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Network,
    Sound,
    Battery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Block {
    Connectivity(usize),
    NowPlaying,
    Focus,
    DarkMode { wide: bool },
    Battery,
    Brightness,
    Volume,
}

impl Block {
    fn span(self) -> (usize, usize) {
        match self {
            Self::Connectivity(rows) => (2, rows),
            Self::NowPlaying => (2, 2),
            Self::Focus => (2, 1),
            Self::DarkMode { wide: true } => (2, 1),
            Self::DarkMode { wide: false } | Self::Battery => (1, 1),
            Self::Brightness | Self::Volume => (COLUMNS, 1),
        }
    }
}

// First fit placement on a grid that is COLUMNS cells wide
fn pack(spans: &[(usize, usize)]) -> (Vec<(usize, usize)>, usize) {
    let mut used: Vec<[bool; COLUMNS]> = Vec::new();
    let mut places = Vec::with_capacity(spans.len());
    for &(w, h) in spans {
        let w = w.min(COLUMNS);
        let fits = |used: &Vec<[bool; COLUMNS]>, col: usize, row: usize| {
            (row..row + h).all(|r| (col..col + w).all(|c| used.get(r).is_none_or(|line| !line[c])))
        };
        let place = (0..)
            .flat_map(|row| (0..=COLUMNS - w).map(move |col| (col, row)))
            .find(|&(col, row)| fits(&used, col, row))
            .unwrap_or_default();
        let (col, row) = place;
        if used.len() < row + h {
            used.resize(row + h, [false; COLUMNS]);
        }
        for line in &mut used[row..row + h] {
            line[col..col + w].fill(true);
        }
        places.push(place);
    }
    (places, used.len())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Wifi,
    Bluetooth,
    Focus,
    DarkMode,
    Battery,
    Previous,
    PlayPause,
    Next,
    Brightness,
    Volume,
    Mute,
    OutputDevice,
}

impl Target {
    fn is_slider(self) -> bool {
        matches!(self, Self::Brightness | Self::Volume)
    }
}

struct Palette {
    base: Color,
    sheen: [(f32, Color); 2],
    rim: [(f32, Color); 3],
    shadow: Color,
    tile: Color,
    tile_rim: Color,
    text: Color,
    weak: Color,
    off: Color,
    accent: Color,
    on_accent: Color,
    track: Color,
    fill: Color,
    knob_rim: Color,
}

impl Palette {
    fn new(dark: bool, tint: f32, accent: [u8; 3]) -> Self {
        let tint = tint.clamp(0.0, 1.0);
        let white = |a| Color::rgba(1.0, 1.0, 1.0, a);
        let black = |a| Color::rgba(0.0, 0.0, 0.0, a);
        let [r, g, b] = accent.map(|v| f32::from(v) / 255.0);
        let on_accent = if 0.299 * r + 0.587 * g + 0.114 * b > 0.72 {
            Color::rgba(0.0, 0.0, 0.0, 0.85)
        } else {
            white(1.0)
        };
        let accent = Color::rgb8(accent);
        // Without a backdrop blur the panel needs more body than the dock to stay readable
        if dark {
            Self {
                base: Color::rgba(0.11, 0.11, 0.13, 0.62 + 0.3 * tint),
                sheen: [(0.0, white(0.12)), (1.0, white(0.03))],
                rim: [(0.0, white(0.5)), (0.5, white(0.1)), (1.0, white(0.2))],
                shadow: black(0.3),
                tile: white(0.1),
                tile_rim: white(0.14),
                text: white(0.95),
                weak: white(0.6),
                off: white(0.16),
                accent,
                on_accent,
                track: white(0.14),
                fill: white(0.92),
                knob_rim: black(0.25),
            }
        } else {
            Self {
                base: Color::rgba(0.95, 0.95, 0.96, 0.66 + 0.25 * tint),
                sheen: [(0.0, white(0.5)), (1.0, white(0.12))],
                rim: [(0.0, white(0.95)), (0.5, white(0.45)), (1.0, white(0.7))],
                shadow: black(0.14),
                tile: white(0.55),
                tile_rim: white(0.85),
                text: black(0.88),
                weak: black(0.5),
                off: black(0.08),
                accent,
                on_accent,
                track: black(0.1),
                fill: white(1.0),
                knob_rim: black(0.18),
            }
        }
    }
}

struct Fonts {
    title: TextFormat,
    small: TextFormat,
    small_center: TextFormat,
    icons: TextFormat,
    icons_small: TextFormat,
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
        let icon = pick(ICON_FONTS);
        Ok(Self {
            title: factory.text_format(text, 13.0 * scale, 600, Align::Leading)?,
            small: factory.text_format(text, 11.0 * scale, 400, Align::Leading)?,
            small_center: factory.text_format(text, 11.0 * scale, 500, Align::Center)?,
            icons: factory.text_format(icon, 16.0 * scale, 400, Align::Center)?,
            icons_small: factory.text_format(icon, 13.0 * scale, 400, Align::Center)?,
        })
    }
}

fn fit(factory: &Factory, format: &TextFormat, text: &str, width: f32) -> String {
    if factory.text_width(format, text) <= width {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>().trim_end().to_owned() + "\u{2026}";
        if factory.text_width(format, &candidate) <= width {
            return candidate;
        }
    }
    String::new()
}

struct State {
    wifi: Option<bool>,
    network: Option<String>,
    bluetooth: Option<bool>,
    dark: bool,
    volume: Option<sys::Volume>,
    device: Option<String>,
    brightness: Option<f32>,
    playing: Option<NowPlaying>,
    battery: Option<sys::Battery>,
}

fn open_audio() -> Option<sys::Audio> {
    sys::Audio::new()
        .inspect_err(|e| log::warn!("audio endpoint unavailable: {e}"))
        .ok()
}

fn open_media() -> Option<sys::Media> {
    sys::Media::open()
        .inspect_err(|e| log::warn!("media session manager unavailable: {e}"))
        .ok()
}

// Everything heavy lives here and is dropped as soon as the panel closes
struct Panel {
    window: OwnedWindow,
    target: Option<LayeredTarget>,
    radios: Option<sys::Radios>,
    media: Option<sys::Media>,
    brightness: Option<sys::Brightness>,
    audio: Option<sys::Audio>,
    state: State,
    hits: Vec<(Target, Rect)>,
    press: Option<Target>,
    origin: (i32, i32),
    monitor: Monitor,
    opened: Option<Instant>,
}

pub struct ControlCenter {
    factory: Rc<Factory>,
    fonts: Fonts,
    config: ControlCenterConfig,
    appearance: Appearance,
    bar_height: f32,
    panel: Option<Panel>,
    closed_at: Option<Instant>,
    only: Option<Status>,
    anchor: Option<i32>,
}

impl ControlCenter {
    pub fn new(config: &Config) -> Result<Self, ShellError> {
        let factory = Factory::shared()?;
        let fonts = Fonts::new(&factory, config.appearance.font_scale)?;
        let mut center = Self {
            factory,
            fonts,
            config: config.control_center.clone(),
            appearance: config.appearance.clone(),
            bar_height: 0.0,
            panel: None,
            closed_at: None,
            only: None,
            anchor: None,
        };
        center.apply_config(config)?;
        Ok(center)
    }

    pub fn apply_config(&mut self, config: &Config) -> Result<(), ShellError> {
        if config.appearance.font_scale != self.appearance.font_scale {
            self.fonts = Fonts::new(&self.factory, config.appearance.font_scale)?;
        }
        self.config = config.control_center.clone();
        self.appearance = config.appearance.clone();
        self.bar_height = if config.general.enabled && config.menubar.enabled {
            config.menubar.height as f32
        } else {
            0.0
        };
        if self.panel.is_some() {
            self.render();
        }
        Ok(())
    }

    pub fn toggle(&mut self) {
        self.toggle_view(None, None);
    }

    // anchor is the screen x of the menu bar icon, in pixels
    pub fn toggle_status(&mut self, status: Status, anchor: i32) {
        self.toggle_view(Some(status), Some(anchor));
    }

    fn toggle_view(&mut self, only: Option<Status>, anchor: Option<i32>) {
        let same = self.only == only;
        if self.panel.is_some() {
            self.close();
            if same {
                return;
            }
        } else if same
            && self
                .closed_at
                .is_some_and(|at| at.elapsed() <= REOPEN_GUARD)
        {
            return;
        }
        self.only = only;
        self.anchor = anchor;
        self.open();
    }

    pub fn open(&mut self) {
        if self.panel.is_some() {
            return;
        }
        let window = match sys::create_panel_window(PANEL_CLASS) {
            Ok(window) => window,
            Err(e) => {
                log::error!("control centre window failed: {e}");
                return;
            }
        };
        // Each backend loads its own system DLLs and threads, so a status panel opens only the one it shows
        let config = &self.config;
        let mut audio = None;
        let full = match self.only {
            None => true,
            Some(Status::Network) => false,
            Some(Status::Battery) => sys::battery().is_none(),
            Some(Status::Sound) => {
                audio = open_audio();
                audio.as_ref().and_then(sys::Audio::volume).is_none()
            }
        };
        if full && config.volume && audio.is_none() {
            audio = open_audio();
        }
        let connectivity = full && (config.wifi || config.bluetooth);
        let network = connectivity || self.only == Some(Status::Network);
        let radios = network.then(sys::Radios::open);
        let media = (full && config.now_playing).then(open_media).flatten();
        let brightness = (full && config.brightness)
            .then(sys::Brightness::open)
            .flatten();
        let mut panel = Panel {
            window,
            target: None,
            radios,
            media,
            brightness,
            audio,
            state: State {
                wifi: None,
                network: None,
                bluetooth: None,
                dark: false,
                volume: None,
                device: None,
                brightness: None,
                playing: None,
                battery: None,
            },
            hits: Vec::new(),
            press: None,
            origin: (0, 0),
            monitor: sys::cursor_monitor(),
            opened: None,
        };
        panel.refresh(self.config.output_device);
        if sys::motion_allowed(self.appearance.reduce_motion) {
            panel.opened = Some(Instant::now());
            panel.window.set_timer(OPEN_TIMER, FRAME_MS);
        }
        self.panel = Some(panel);
        self.render();
        if let Some(panel) = &self.panel {
            panel.window.show();
            sys::activate_window(panel.window.hwnd());
            log::info!("control centre opened");
        }
    }

    pub fn close(&mut self) {
        if self.panel.take().is_some() {
            self.closed_at = Some(Instant::now());
            log::info!("control centre closed");
        }
    }

    pub fn handle(&mut self, event: Event) {
        let Some(panel) = &mut self.panel else { return };
        match event {
            Event::Panel(input) => self.input(input),
            Event::ControlsChanged
            | Event::VolumeChanged
            | Event::AudioDeviceChanged
            | Event::NetworkChanged
            | Event::PowerChanged
            | Event::ThemeChanged => {
                if event == Event::AudioDeviceChanged {
                    if let Some(audio) = &mut panel.audio {
                        audio.reconnect();
                    }
                }
                if let Some(media) = &mut panel.media {
                    media.attach();
                }
                panel.refresh(self.config.output_device);
                self.render();
            }
            Event::DisplayChanged => self.render(),
            _ => {}
        }
    }

    fn input(&mut self, input: Input) {
        let Some(panel) = &mut self.panel else { return };
        let scale = panel.monitor.dpi as f32 / 96.0;
        let dips = |x: i32, y: i32| (x as f32 / scale, y as f32 / scale);
        match input {
            Input::Key(VK_ESCAPE) | Input::Deactivated => self.close(),
            Input::Down { x, y } => {
                let (x, y) = dips(x, y);
                panel.press = panel.hit(x, y);
                if let Some(target) = panel.press.filter(|t| t.is_slider()) {
                    panel.slide(target, x);
                    self.render();
                }
            }
            Input::Move { x, y } => {
                if let Some(target) = panel.press.filter(|t| t.is_slider()) {
                    panel.slide(target, dips(x, y).0);
                    self.render();
                }
            }
            Input::Up { x, y } => {
                let (x, y) = dips(x, y);
                let Some(target) = panel.press.take() else {
                    return;
                };
                if target.is_slider() || panel.hit(x, y) != Some(target) {
                    return;
                }
                if self.activate(target) {
                    self.close();
                } else if let Some(panel) = &mut self.panel {
                    panel.refresh(self.config.output_device);
                    self.render();
                }
            }
            Input::CaptureLost => panel.press = None,
            Input::Timer(OPEN_TIMER) => {
                if panel.opened.is_none_or(|at| at.elapsed() >= OPEN_TIME) {
                    panel.opened = None;
                    panel.window.kill_timer(OPEN_TIMER);
                }
                self.render();
            }
            _ => {}
        }
    }

    // Returns true when the action hands over to another window and the panel should go
    fn activate(&mut self, target: Target) -> bool {
        let Some(panel) = &mut self.panel else {
            return false;
        };
        let state = &panel.state;
        match target {
            Target::Wifi => match state.wifi {
                Some(on) => panel.radios.iter().for_each(|r| r.set_wifi(!on)),
                None => {
                    sys::shell_open("ms-settings:network-wifi");
                    return true;
                }
            },
            Target::Bluetooth => match state.bluetooth {
                Some(on) => panel.radios.iter().for_each(|r| r.set_bluetooth(!on)),
                None => {
                    sys::shell_open("ms-settings:bluetooth");
                    return true;
                }
            },
            Target::Focus => {
                sys::shell_open("ms-settings:notifications");
                return true;
            }
            Target::DarkMode => {
                match theme::set_system_dark(!state.dark) {
                    Ok(()) => sys::broadcast_theme_change(),
                    Err(e) => log::error!("dark mode switch failed: {e}"),
                }
                panel.state.dark = !state.dark;
            }
            Target::Battery => {
                sys::shell_open("ms-settings:batterysaver");
                return true;
            }
            Target::OutputDevice => {
                sys::shell_open("ms-settings:sound");
                return true;
            }
            Target::Previous => panel.media.iter().for_each(sys::Media::previous),
            Target::PlayPause => panel.media.iter().for_each(sys::Media::toggle),
            Target::Next => panel.media.iter().for_each(sys::Media::next),
            Target::Mute => {
                if let (Some(audio), Some(volume)) = (&panel.audio, state.volume) {
                    audio.set_mute(!volume.muted);
                }
            }
            Target::Brightness | Target::Volume => {}
        }
        false
    }

    fn blocks(&self, state: &State) -> Vec<Block> {
        let config = &self.config;
        match self.only {
            Some(Status::Network) => {
                let rows = usize::from(config.wifi) + usize::from(config.bluetooth);
                return vec![Block::Connectivity(if rows == 0 { 2 } else { rows })];
            }
            Some(Status::Sound) if state.volume.is_some() => return vec![Block::Volume],
            Some(Status::Battery) if state.battery.is_some() => return vec![Block::Battery],
            _ => {}
        }
        let connectivity = usize::from(config.wifi) + usize::from(config.bluetooth);
        let battery = config.battery && state.battery.is_some();
        let mut blocks = Vec::new();
        if connectivity > 0 {
            blocks.push(Block::Connectivity(connectivity));
        }
        if config.now_playing {
            blocks.push(Block::NowPlaying);
        }
        if config.focus {
            blocks.push(Block::Focus);
        }
        if config.dark_mode {
            blocks.push(Block::DarkMode { wide: !battery });
        }
        if battery {
            blocks.push(Block::Battery);
        }
        if config.brightness && state.brightness.is_some() {
            blocks.push(Block::Brightness);
        }
        if config.volume && state.volume.is_some() {
            blocks.push(Block::Volume);
        }
        blocks
    }

    fn render(&mut self) {
        let Some(mut panel) = self.panel.take() else {
            return;
        };
        let blocks = self.blocks(&panel.state);
        let spans: Vec<_> = blocks.iter().map(|b| b.span()).collect();
        let (places, rows) = pack(&spans);
        let rows = rows.max(1) as f32;
        let columns = places
            .iter()
            .zip(&spans)
            .map(|(&(col, _), &(w, _))| col + w.min(COLUMNS))
            .max()
            .unwrap_or(COLUMNS) as f32;
        let width = PAD * 2.0 + columns * UNIT + (columns - 1.0) * GAP;
        let height = PAD * 2.0 + rows * UNIT + (rows - 1.0) * GAP;

        let monitor = panel.monitor;
        let scale = monitor.dpi as f32 / 96.0;
        let size = (
            (width * scale).ceil() as u32,
            (height * scale).ceil() as u32,
        );
        let edge = (EDGE * scale).round() as i32;
        let left = match self.anchor {
            Some(anchor) => (anchor - size.0 as i32 / 2)
                .clamp(monitor.left + edge, monitor.right - edge - size.0 as i32),
            None => monitor.right - ((width + EDGE) * scale).round() as i32,
        };
        panel.origin = (
            left,
            monitor.top + ((self.bar_height + DROP) * scale).round() as i32,
        );
        if panel.target.as_ref().is_some_and(|t| t.size() != size) {
            panel.target = None;
        }
        if panel.target.is_none() {
            match self.factory.layered(size.0, size.1, monitor.dpi as f32) {
                Ok(target) => panel.target = Some(target),
                Err(e) => {
                    log::error!("control centre surface failed: {e}");
                    self.panel = Some(panel);
                    return;
                }
            }
        }

        let dark = theme::is_dark(self.appearance.theme);
        let palette = Palette::new(
            dark,
            self.appearance.tint_opacity,
            theme::accent(&self.appearance),
        );
        let mut hits = Vec::new();
        let result = panel.target.as_ref().map(|target| {
            target.draw(&self.factory, |canvas| {
                let painter = Painter {
                    canvas,
                    factory: &self.factory,
                    fonts: &self.fonts,
                    palette: &palette,
                    state: &panel.state,
                    config: &self.config,
                };
                painter.background(width, height, self.appearance.corner_radius as f32);
                for (block, (col, row)) in blocks.iter().zip(places) {
                    let (w, h) = block.span();
                    let left = PAD + col as f32 * (UNIT + GAP);
                    let top = PAD + row as f32 * (UNIT + GAP);
                    let rect = Rect::new(
                        left,
                        top,
                        left + w as f32 * UNIT + (w - 1) as f32 * GAP,
                        top + h as f32 * UNIT + (h - 1) as f32 * GAP,
                    );
                    painter.block(*block, rect, &mut hits);
                }
            })
        });
        panel.hits = hits;
        match result {
            Some(Ok(())) => {
                // Drops in from just under the menu bar while fading in
                let t = panel.opened.map_or(1.0, |at| {
                    (at.elapsed().as_secs_f32() / OPEN_TIME.as_secs_f32()).min(1.0)
                });
                let ease = 1.0 - (1.0 - t).powi(3);
                let lift = ((1.0 - ease) * 10.0 * panel.monitor.dpi as f32 / 96.0).round() as i32;
                if let Some(target) = &panel.target {
                    let (x, y) = (panel.origin.0, panel.origin.1 - lift);
                    if let Err(e) = target.present_faded(panel.window.hwnd(), x, y, ease) {
                        log::error!("control centre present failed: {e}");
                    }
                }
            }
            Some(Err(DrawError::Recreate)) => panel.target = None,
            Some(Err(DrawError::Other(e))) => log::error!("control centre draw failed: {e}"),
            None => {}
        }
        self.panel = Some(panel);
    }
}

impl Panel {
    fn refresh(&mut self, output_device: bool) {
        let state = &mut self.state;
        let radios = self.radios.as_ref();
        state.wifi = radios.and_then(sys::Radios::wifi);
        state.network = radios
            .filter(|_| state.wifi != Some(false))
            .and_then(|_| sys::network_name());
        state.bluetooth = radios.and_then(sys::Radios::bluetooth);
        state.dark = !theme::system_uses_light_theme();
        state.volume = self.audio.as_ref().and_then(sys::Audio::volume);
        state.device = output_device
            .then(|| self.audio.as_ref().and_then(sys::Audio::device_name))
            .flatten();
        state.brightness = self.brightness.as_ref().and_then(sys::Brightness::get);
        state.playing = self.media.as_ref().and_then(sys::Media::now_playing);
        state.battery = sys::battery();
    }

    fn hit(&self, x: f32, y: f32) -> Option<Target> {
        self.hits
            .iter()
            .find(|(_, rect)| rect.contains(x, y))
            .map(|(target, _)| *target)
    }

    fn slide(&mut self, target: Target, x: f32) {
        let Some((_, track)) = self.hits.iter().find(|(t, _)| *t == target) else {
            return;
        };
        let level = ((x - track.left) / track.width()).clamp(0.0, 1.0);
        match target {
            Target::Brightness => {
                let changed = self
                    .state
                    .brightness
                    .is_none_or(|old| (old - level).abs() >= 0.01);
                if let (Some(brightness), true) = (&self.brightness, changed) {
                    brightness.set(level);
                    self.state.brightness = Some(level);
                }
            }
            Target::Volume => {
                if let Some(audio) = &self.audio {
                    audio.set_volume(level);
                    if let Some(volume) = &mut self.state.volume {
                        volume.level = level;
                    }
                }
            }
            _ => {}
        }
    }
}

struct Painter<'a> {
    canvas: &'a Canvas<'a>,
    factory: &'a Factory,
    fonts: &'a Fonts,
    palette: &'a Palette,
    state: &'a State,
    config: &'a ControlCenterConfig,
}

impl Painter<'_> {
    fn background(&self, width: f32, height: f32, corner: f32) {
        let p = self.palette;
        let radius = 26.0_f32.max(corner);
        let panel = Rect::new(0.5, 0.5, width - 0.5, height - 0.5);
        self.canvas
            .stroke_rounded_rect(panel, radius, 1.0, p.shadow);
        let inner = Rect::new(1.0, 1.0, width - 1.0, height - 1.0);
        self.canvas.fill_rounded_rect(inner, radius - 0.5, p.base);
        self.canvas
            .fill_rounded_rect_gradient(inner, radius - 0.5, &p.sheen);
        let rim = Rect::new(1.5, 1.5, width - 1.5, height - 1.5);
        self.canvas
            .stroke_rounded_rect_gradient(rim, radius - 1.0, 1.0, &p.rim);
    }

    fn tile(&self, rect: Rect) {
        self.canvas.fill_rounded_rect(rect, 18.0, self.palette.tile);
        self.canvas
            .stroke_rounded_rect(rect, 18.0, 1.0, self.palette.tile_rim);
    }

    fn button(&self, cx: f32, cy: f32, glyph: &str, on: bool) {
        let p = self.palette;
        self.canvas
            .fill_circle(cx, cy, 16.0, if on { p.accent } else { p.off });
        let rect = Rect::new(cx - 16.0, cy - 16.0, cx + 16.0, cy + 16.0);
        self.canvas.text(
            &self.fonts.icons,
            glyph,
            rect,
            if on { p.on_accent } else { p.text },
        );
    }

    fn labels(&self, left: f32, right: f32, cy: f32, title: &str, subtitle: &str) {
        let width = right - left;
        let title = fit(self.factory, &self.fonts.title, title, width);
        let subtitle = fit(self.factory, &self.fonts.small, subtitle, width);
        self.canvas.text(
            &self.fonts.title,
            &title,
            Rect::new(left, cy - 17.0, right, cy),
            self.palette.text,
        );
        self.canvas.text(
            &self.fonts.small,
            &subtitle,
            Rect::new(left, cy, right, cy + 15.0),
            self.palette.weak,
        );
    }

    fn block(&self, block: Block, rect: Rect, hits: &mut Vec<(Target, Rect)>) {
        self.tile(rect);
        match block {
            Block::Connectivity(_) => self.connectivity(rect, hits),
            Block::NowPlaying => self.now_playing(rect, hits),
            Block::Focus => {
                let cy = rect.top + UNIT / 2.0;
                self.button(rect.left + 28.0, cy, "\u{E708}", false);
                self.labels(
                    rect.left + 52.0,
                    rect.right - 10.0,
                    cy,
                    "Focus",
                    "Notifications",
                );
                hits.push((Target::Focus, rect));
            }
            Block::DarkMode { wide } => {
                let on = self.state.dark;
                if wide {
                    let cy = rect.top + UNIT / 2.0;
                    self.button(rect.left + 28.0, cy, "\u{E793}", on);
                    let subtitle = if on { "On" } else { "Off" };
                    self.labels(
                        rect.left + 52.0,
                        rect.right - 10.0,
                        cy,
                        "Dark Mode",
                        subtitle,
                    );
                } else {
                    let (cx, _) = rect.center();
                    self.button(cx, rect.top + 26.0, "\u{E793}", on);
                    self.caption(rect, "Dark Mode");
                }
                hits.push((Target::DarkMode, rect));
            }
            Block::Battery => {
                if let Some(battery) = self.state.battery {
                    self.battery(rect, battery);
                }
                hits.push((Target::Battery, rect));
            }
            Block::Brightness => {
                let level = self.state.brightness.unwrap_or(0.0);
                let track = self.slider(rect, "Display", "\u{E706}", level);
                hits.push((Target::Brightness, track));
            }
            Block::Volume => self.volume(rect, hits),
        }
    }

    fn caption(&self, rect: Rect, text: &str) {
        let text = fit(
            self.factory,
            &self.fonts.small_center,
            text,
            rect.width() - 8.0,
        );
        self.canvas.text(
            &self.fonts.small_center,
            &text,
            Rect::new(
                rect.left + 4.0,
                rect.bottom - 24.0,
                rect.right - 4.0,
                rect.bottom - 8.0,
            ),
            self.palette.text,
        );
    }

    fn connectivity(&self, rect: Rect, hits: &mut Vec<(Target, Rect)>) {
        let state = self.state;
        let switch = |value: Option<bool>| match value {
            Some(true) => "On",
            Some(false) => "Off",
            None => "Unavailable",
        };
        let mut rows = Vec::new();
        if self.config.wifi {
            let subtitle = match (&state.network, state.wifi) {
                (Some(name), Some(true)) => name.clone(),
                _ => switch(state.wifi).to_owned(),
            };
            rows.push((Target::Wifi, "\u{E701}", "Wi-Fi", subtitle, state.wifi));
        }
        if self.config.bluetooth {
            let subtitle = switch(state.bluetooth).to_owned();
            rows.push((
                Target::Bluetooth,
                "\u{E702}",
                "Bluetooth",
                subtitle,
                state.bluetooth,
            ));
        }
        let row_height = rect.height() / rows.len().max(1) as f32;
        for (i, (target, glyph, title, subtitle, on)) in rows.into_iter().enumerate() {
            let top = rect.top + i as f32 * row_height;
            let cy = top + row_height / 2.0;
            self.button(rect.left + 28.0, cy, glyph, on == Some(true));
            self.labels(rect.left + 52.0, rect.right - 10.0, cy, title, &subtitle);
            hits.push((
                target,
                Rect::new(rect.left, top, rect.right, top + row_height),
            ));
        }
    }

    fn now_playing(&self, rect: Rect, hits: &mut Vec<(Target, Rect)>) {
        let p = self.palette;
        let art = Rect::new(
            rect.left + 14.0,
            rect.top + 14.0,
            rect.left + 58.0,
            rect.top + 58.0,
        );
        self.canvas.fill_rounded_rect(art, 10.0, p.off);
        self.canvas.text(&self.fonts.icons, "\u{E8D6}", art, p.weak);
        let text_left = rect.left + 14.0;
        let text_right = rect.right - 12.0;
        let (title, artist, playing) = match &self.state.playing {
            Some(now) => (now.title.as_str(), now.artist.as_str(), now.playing),
            None => ("Not Playing", "", false),
        };
        let title = fit(
            self.factory,
            &self.fonts.title,
            title,
            text_right - text_left,
        );
        let artist = fit(
            self.factory,
            &self.fonts.small,
            artist,
            text_right - text_left,
        );
        self.canvas.text(
            &self.fonts.title,
            &title,
            Rect::new(text_left, rect.top + 66.0, text_right, rect.top + 84.0),
            p.text,
        );
        self.canvas.text(
            &self.fonts.small,
            &artist,
            Rect::new(text_left, rect.top + 84.0, text_right, rect.top + 100.0),
            p.weak,
        );
        let active = self.state.playing.is_some();
        let color = if active { p.text } else { p.weak };
        let controls = [
            (Target::Previous, "\u{E892}"),
            (
                Target::PlayPause,
                if playing { "\u{E769}" } else { "\u{E768}" },
            ),
            (Target::Next, "\u{E893}"),
        ];
        let (cx, _) = rect.center();
        let bottom = rect.bottom - 10.0;
        for (i, (target, glyph)) in controls.into_iter().enumerate() {
            let x = cx + (i as f32 - 1.0) * 40.0;
            let button = Rect::new(x - 18.0, bottom - 32.0, x + 18.0, bottom);
            self.canvas.text(&self.fonts.icons, glyph, button, color);
            if active {
                hits.push((target, button));
            }
        }
    }

    fn battery(&self, rect: Rect, battery: sys::Battery) {
        let p = self.palette;
        let (cx, _) = rect.center();
        let body = Rect::new(cx - 15.0, rect.top + 18.0, cx + 13.0, rect.top + 32.0);
        self.canvas.stroke_rounded_rect(body, 4.0, 1.2, p.text);
        let cap = Rect::new(
            body.right + 1.5,
            body.top + 4.5,
            body.right + 3.0,
            body.bottom - 4.5,
        );
        self.canvas.fill_rounded_rect(cap, 0.75, p.text);
        let level = f32::from(battery.percent.clamp(5, 100)) / 100.0;
        let fill = Rect::new(
            body.left + 2.0,
            body.top + 2.0,
            body.left + 2.0 + (body.width() - 4.0) * level,
            body.bottom - 2.0,
        );
        let color = match battery {
            _ if battery.charging => Color::rgba(0.25, 0.78, 0.38, 1.0),
            _ if battery.percent <= 20 => Color::rgba(0.92, 0.26, 0.24, 1.0),
            _ => p.text,
        };
        self.canvas.fill_rounded_rect(fill, 2.0, color);
        self.caption(rect, &format!("{}%", battery.percent));
    }

    fn slider(&self, rect: Rect, title: &str, glyph: &str, level: f32) -> Rect {
        let p = self.palette;
        let left = rect.left + 14.0;
        let right = rect.right - 14.0;
        let title = fit(self.factory, &self.fonts.title, title, right - left - 16.0);
        self.canvas.text(
            &self.fonts.title,
            &title,
            Rect::new(left, rect.top + 8.0, right, rect.top + 28.0),
            p.text,
        );
        let track = Rect::new(left, rect.top + 36.0, right, rect.top + 58.0);
        let radius = track.height() / 2.0;
        self.canvas.fill_rounded_rect(track, radius, p.track);
        let level = level.clamp(0.0, 1.0);
        let knob_x = track.left + radius + (track.width() - radius * 2.0) * level;
        let filled = Rect::new(track.left, track.top, knob_x + radius, track.bottom);
        self.canvas.fill_rounded_rect(filled, radius, p.fill);
        self.canvas.stroke_rounded_rect(
            Rect::new(knob_x - radius, track.top, knob_x + radius, track.bottom),
            radius,
            1.0,
            p.knob_rim,
        );
        let icon = Rect::new(
            track.left,
            track.top,
            track.left + track.height() + 4.0,
            track.bottom,
        );
        self.canvas.text(
            &self.fonts.icons_small,
            glyph,
            icon,
            Color::rgba(0.0, 0.0, 0.0, 0.55),
        );
        track
    }

    fn volume(&self, rect: Rect, hits: &mut Vec<(Target, Rect)>) {
        let volume = self.state.volume.unwrap_or(sys::Volume {
            level: 0.0,
            muted: true,
        });
        let glyph = match volume.level {
            _ if volume.muted => "\u{E74F}",
            l if l < 0.34 => "\u{E993}",
            l if l < 0.67 => "\u{E994}",
            _ => "\u{E995}",
        };
        let title = match &self.state.device {
            Some(device) => format!("{device}  \u{203A}"),
            None => "Sound".to_owned(),
        };
        let track = self.slider(
            rect,
            &title,
            glyph,
            if volume.muted { 0.0 } else { volume.level },
        );
        if self.state.device.is_some() {
            hits.push((
                Target::OutputDevice,
                Rect::new(rect.left, rect.top, rect.right, track.top - 2.0),
            ));
        }
        let mute = Rect::new(
            track.left,
            track.top,
            track.left + track.height() + 4.0,
            track.bottom,
        );
        hits.push((Target::Mute, mute));
        hits.push((Target::Volume, track));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_default_tiles_like_macos() {
        let blocks = [
            Block::Connectivity(2),
            Block::NowPlaying,
            Block::Focus,
            Block::DarkMode { wide: false },
            Block::Battery,
            Block::Brightness,
            Block::Volume,
        ];
        let spans: Vec<_> = blocks.iter().map(|b| b.span()).collect();
        let (places, rows) = pack(&spans);
        assert_eq!(
            places,
            vec![(0, 0), (2, 0), (0, 2), (2, 2), (3, 2), (0, 3), (0, 4)]
        );
        assert_eq!(rows, 5);
    }

    #[test]
    fn small_tiles_fill_gaps() {
        let (places, rows) = pack(&[(2, 1), (4, 1), (1, 1), (1, 1)]);
        assert_eq!(places, vec![(0, 0), (0, 1), (2, 0), (3, 0)]);
        assert_eq!(rows, 2);
    }

    #[test]
    fn empty_grid_has_no_rows() {
        assert_eq!(pack(&[]), (vec![], 0));
    }
}
