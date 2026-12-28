use std::collections::HashMap;
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use verre_core::config::{
    Appearance, ClickAction, Config, Dock as DockConfig, DockDisplay, PinnedApp,
};
use verre_core::{taskbar_pins, theme};
use verre_render::d2d::{
    Align, Bitmap, Canvas, Color, DrawError, Factory, LayeredTarget, Rect, TextFormat,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{ABN_FULLSCREENAPP, ABN_POSCHANGED};

use crate::sys::{self, AppWindow, Event, Input, MenuItem, Monitor};
use crate::ShellError;

const DOCK_CLASS: &str = "VerreDock";
const TEXT_FONTS: [&str; 2] = ["Segoe UI Variable Text", "Segoe UI"];
const ANIM_TIMER: usize = 1;
const HIDE_TIMER: usize = 2;
const HIDE_DELAY_MS: u32 = 400;
const PIN_REFRESH: Duration = Duration::from_secs(5);
const MAGNIFY_SECS: f32 = 0.12;
const SLIDE_SECS: f32 = 0.2;
const HOP_SECS: f32 = 0.55;
const HOP_HEIGHT: f32 = 7.0;
const MAX_HOPS: u32 = 3;
const MIN_FRAME: Duration = Duration::from_millis(8);
const DRAG_THRESHOLD: f32 = 5.0;
const LABEL_HEIGHT: f32 = 34.0;
const MARGIN: f32 = 8.0;
const REVEAL_STRIP: f32 = 2.0;
const RANGE_SLOTS: f32 = 3.0;
// Nearly invisible, but keeps the layered window hit testable
const HIT_ALPHA: f32 = 0.01;

const MENU_OPEN: u32 = 1;
const MENU_PIN: u32 = 2;
const MENU_QUIT: u32 = 3;
const MENU_SETTINGS: u32 = 4;
const MENU_WINDOW: u32 = 100;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    OpenSettings,
    SavePinned(Vec<PinnedApp>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SlotKind {
    Icon,
    Separator,
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Start,
    App {
        pinned: Option<PinnedApp>,
        launch: PathBuf,
    },
    Separator,
}

#[derive(Debug, Clone)]
struct Item {
    kind: Kind,
    key: String,
    name: String,
    windows: Vec<AppWindow>,
}

impl Item {
    fn slot(&self) -> SlotKind {
        match self.kind {
            Kind::Separator => SlotKind::Separator,
            _ => SlotKind::Icon,
        }
    }

    fn pinned(&self) -> Option<&PinnedApp> {
        match &self.kind {
            Kind::App { pinned, .. } => pinned.as_ref(),
            _ => None,
        }
    }

    fn icon_path(&self) -> Option<&Path> {
        match &self.kind {
            Kind::App { launch, .. } => Some(launch),
            _ => None,
        }
    }
}

pub fn expand_env(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        let Some(len) = rest[start + 1..].find('%') else {
            break;
        };
        let name = &rest[start + 1..start + 1 + len];
        out.push_str(&rest[..start]);
        match std::env::var(name) {
            Ok(value) if !name.is_empty() => out.push_str(&value),
            _ => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

fn app_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

// Discord, Slack and others pin a small starter next to the versioned app-1.2.3 folder the app runs from
fn starts_app(pinned: &str, running: &str) -> bool {
    pinned == running
        || pinned
            .rsplit_once('\\')
            .and_then(|(dir, _)| running.strip_prefix(dir)?.strip_prefix(r"\app-"))
            .is_some_and(|version| version.starts_with(|c: char| c.is_ascii_digit()))
}

fn is_shortcut(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
}

fn falloff(distance: f32) -> f32 {
    if distance >= 1.0 {
        0.0
    } else {
        ((PI * distance).cos() + 1.0) / 2.0
    }
}

fn approach(current: f32, target: f32, step: f32) -> f32 {
    if current < target {
        (current + step).min(target)
    } else {
        (current - step).max(target)
    }
}

// Leaves the ground and lands without a jolt
fn hop_lift(laps: f32) -> f32 {
    (PI * laps).sin().powi(2)
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Metrics {
    icon: f32,
    gap: f32,
    inset: f32,
    panel: f32,
    separator: f32,
    max_scale: f32,
    headroom: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct Slot {
    rect: Rect,
    scale: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct Layout {
    panel: Rect,
    slots: Vec<Slot>,
}

impl Metrics {
    fn new(config: &DockConfig) -> Self {
        let icon = config.icon_size.clamp(24, 128) as f32;
        let gap = (icon * 0.16).round().max(4.0);
        let inset = (icon * 0.14).round().max(5.0);
        let max_scale = if config.magnification {
            config.magnification_strength.clamp(1.0, 3.0)
        } else {
            1.0
        };
        Self {
            icon,
            gap,
            inset,
            panel: icon + inset * 2.0,
            separator: gap * 2.0 + 1.0,
            max_scale,
            headroom: icon * (max_scale - 1.0) + LABEL_HEIGHT,
        }
    }

    fn slot_width(&self, kind: SlotKind, scale: f32) -> f32 {
        match kind {
            SlotKind::Icon => self.icon * scale + self.gap,
            SlotKind::Separator => self.separator,
        }
    }

    fn height(&self) -> f32 {
        self.headroom + self.panel + MARGIN
    }

    fn base_width(&self, slots: &[SlotKind]) -> f32 {
        slots.iter().map(|s| self.slot_width(*s, 1.0)).sum::<f32>() + self.gap
    }

    // Upper bound of the magnified width: the falloff sums to at most RANGE_SLOTS + 1 icons
    fn max_width(&self, slots: &[SlotKind]) -> f32 {
        self.base_width(slots) + self.icon * (self.max_scale - 1.0) * (RANGE_SLOTS + 1.0)
    }

    fn layout(
        &self,
        slots: &[SlotKind],
        width: f32,
        panel_bottom: f32,
        hover: Option<f32>,
        magnify: f32,
    ) -> Layout {
        let range = RANGE_SLOTS * (self.icon + self.gap);
        let mut x = (width - self.base_width(slots)) / 2.0 + self.gap / 2.0;
        let scales: Vec<f32> = slots
            .iter()
            .map(|kind| {
                let w = self.slot_width(*kind, 1.0);
                let center = x + w / 2.0;
                x += w;
                match (kind, hover) {
                    (SlotKind::Icon, Some(hover)) => {
                        1.0 + (self.max_scale - 1.0)
                            * magnify
                            * falloff((hover - center).abs() / range)
                    }
                    _ => 1.0,
                }
            })
            .collect();
        let total = slots
            .iter()
            .zip(&scales)
            .map(|(kind, scale)| self.slot_width(*kind, *scale))
            .sum::<f32>()
            + self.gap;
        let panel = Rect::new(
            (width - total) / 2.0,
            panel_bottom - self.panel,
            (width + total) / 2.0,
            panel_bottom,
        );
        let mut x = panel.left + self.gap / 2.0;
        let icon_bottom = panel_bottom - self.inset;
        let slots = slots
            .iter()
            .zip(scales)
            .map(|(kind, scale)| {
                let w = self.slot_width(*kind, scale);
                let rect = match kind {
                    SlotKind::Icon => Rect::new(
                        x + self.gap / 2.0,
                        icon_bottom - self.icon * scale,
                        x + w - self.gap / 2.0,
                        icon_bottom,
                    ),
                    SlotKind::Separator => Rect::new(
                        x + w / 2.0 - 0.5,
                        panel.top + self.inset,
                        x + w / 2.0 + 0.5,
                        panel.bottom - self.inset,
                    ),
                };
                x += w;
                Slot { rect, scale }
            })
            .collect();
        Layout { panel, slots }
    }
}

// Glass look: translucent base, a soft vertical sheen and a bright rim that fades downwards
struct Palette {
    base: Color,
    sheen: [(f32, Color); 2],
    rim: [(f32, Color); 3],
    shadow: Color,
    separator: Color,
    dot: Color,
    label: Color,
    label_rim: Color,
    label_text: Color,
    hit: Color,
}

impl Palette {
    fn new(dark: bool, tint: f32) -> Self {
        let tint = tint.clamp(0.0, 1.0);
        let white = |a| Color::rgba(1.0, 1.0, 1.0, a);
        let hit = Color::rgba(0.0, 0.0, 0.0, HIT_ALPHA);
        if dark {
            Self {
                base: Color::rgba(0.09, 0.09, 0.11, 0.22 + 0.35 * tint),
                sheen: [(0.0, white(0.16)), (1.0, white(0.04))],
                rim: [(0.0, white(0.55)), (0.5, white(0.12)), (1.0, white(0.22))],
                shadow: Color::rgba(0.0, 0.0, 0.0, 0.25),
                separator: white(0.28),
                dot: white(0.75),
                label: Color::rgba(0.11, 0.11, 0.13, 0.78),
                label_rim: white(0.22),
                label_text: white(0.95),
                hit,
            }
        } else {
            Self {
                base: Color::rgba(0.96, 0.96, 0.97, 0.28 + 0.35 * tint),
                sheen: [(0.0, white(0.45)), (1.0, white(0.1))],
                rim: [(0.0, white(0.95)), (0.5, white(0.45)), (1.0, white(0.7))],
                shadow: Color::rgba(0.0, 0.0, 0.0, 0.12),
                separator: Color::rgba(0.0, 0.0, 0.0, 0.18),
                dot: Color::rgba(0.0, 0.0, 0.0, 0.6),
                label: Color::rgba(0.98, 0.98, 0.99, 0.82),
                label_rim: white(0.9),
                label_text: Color::rgba(0.0, 0.0, 0.0, 0.85),
                hit,
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Press {
    index: usize,
    x: f32,
    y: f32,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    index: usize,
    x: f32,
    y: f32,
    out: bool,
}

#[derive(Debug, Clone)]
struct Hop {
    key: String,
    start: Instant,
    landed: u32,
}

impl Hop {
    fn laps(&self) -> f32 {
        self.start.elapsed().as_secs_f32() / HOP_SECS
    }

    // Whether the icon keeps hopping: it only stops on the ground, once the app has a window or after a few hops
    fn goes_on(&mut self, laps: u32, open: bool) -> bool {
        let landed = laps > self.landed;
        self.landed = laps;
        !landed || (!open && laps < MAX_HOPS)
    }
}

pub struct Dock {
    window: sys::DockWindow,
    factory: Rc<Factory>,
    label_font: TextFormat,
    target: Option<LayeredTarget>,
    bitmaps: HashMap<PathBuf, Option<Bitmap>>,
    icons: HashMap<PathBuf, Option<sys::Icon>>,
    icon_px: u32,
    tracker: sys::WindowTracker,
    _hooks: sys::WindowHooks,
    names: HashMap<PathBuf, String>,
    shortcuts: HashMap<PathBuf, Option<PathBuf>>,
    config: DockConfig,
    taskbar_pins: (Option<Instant>, Vec<PinnedApp>),
    appearance: Appearance,
    metrics: Metrics,
    dark: bool,
    monitor: Monitor,
    origin: (i32, i32),
    items: Vec<Item>,
    running: Vec<String>,
    hover: Option<(f32, f32)>,
    magnify: f32,
    shown: f32,
    lowered: f32,
    reveal: bool,
    start_open: bool,
    press: Option<Press>,
    drag: Option<Drag>,
    hop: Option<Hop>,
    frames: Option<sys::FrameClock>,
    last_tick: Instant,
    last_render: Instant,
    visible: bool,
}

fn pick_font(factory: &Factory) -> &'static str {
    TEXT_FONTS
        .into_iter()
        .find(|name| factory.has_font(name))
        .unwrap_or(TEXT_FONTS[1])
}

impl Dock {
    pub fn new(config: &Config) -> Result<Self, ShellError> {
        let window = sys::DockWindow::create(DOCK_CLASS)?;
        let factory = Factory::shared()?;
        let label_font = factory.text_format(
            pick_font(&factory),
            12.0 * config.appearance.font_scale,
            400,
            Align::Center,
        )?;
        let auto_hide = config.dock.auto_hide;
        let mut dock = Self {
            window,
            factory,
            label_font,
            target: None,
            bitmaps: HashMap::new(),
            icons: HashMap::new(),
            icon_px: 0,
            tracker: sys::WindowTracker::default(),
            _hooks: sys::WindowHooks::install(),
            names: HashMap::new(),
            shortcuts: HashMap::new(),
            config: config.dock.clone(),
            taskbar_pins: (None, Vec::new()),
            appearance: config.appearance.clone(),
            metrics: Metrics::new(&config.dock),
            dark: theme::is_dark(config.appearance.theme),
            monitor: sys::primary_monitor(),
            origin: (0, 0),
            items: Vec::new(),
            running: Vec::new(),
            hover: None,
            magnify: 0.0,
            shown: if auto_hide { 0.0 } else { 1.0 },
            lowered: 0.0,
            reveal: !auto_hide,
            start_open: false,
            press: None,
            drag: None,
            hop: None,
            frames: None,
            last_tick: Instant::now(),
            last_render: Instant::now(),
            visible: false,
        };
        dock.rebuild();
        dock.place();
        log::info!("dock shown");
        Ok(dock)
    }

    pub fn apply_config(&mut self, config: &Config) -> Result<(), ShellError> {
        if config.appearance.font_scale != self.appearance.font_scale {
            self.label_font = self.factory.text_format(
                pick_font(&self.factory),
                12.0 * config.appearance.font_scale,
                400,
                Align::Center,
            )?;
        }
        self.config = config.dock.clone();
        self.appearance = config.appearance.clone();
        self.metrics = Metrics::new(&self.config);
        self.dark = theme::is_dark(self.appearance.theme);
        self.reveal = !self.config.auto_hide || self.hover.is_some();
        self.rebuild();
        self.place();
        self.kick();
        Ok(())
    }

    fn scale(&self) -> f32 {
        self.monitor.dpi as f32 / 96.0
    }

    fn slots(&self) -> Vec<SlotKind> {
        self.items.iter().map(Item::slot).collect()
    }

    fn name_for(&mut self, path: &Path) -> String {
        self.names
            .entry(path.to_owned())
            .or_insert_with(|| {
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if is_shortcut(path) {
                    stem
                } else {
                    sys::file_description(path).unwrap_or(stem)
                }
            })
            .clone()
    }

    fn pinned_item(&mut self, pinned: &PinnedApp) -> Item {
        let launch = PathBuf::from(expand_env(&pinned.path.to_string_lossy()));
        let target = if is_shortcut(&launch) {
            self.shortcuts
                .entry(launch.clone())
                .or_insert_with(|| sys::shortcut_target(&launch))
                .clone()
        } else {
            None
        };
        Item {
            key: app_key(target.as_deref().unwrap_or(&launch)),
            name: self.name_for(&launch),
            kind: Kind::App {
                pinned: Some(pinned.clone()),
                launch,
            },
            windows: Vec::new(),
        }
    }

    // Returns true when the set of slots changed
    fn rebuild(&mut self) -> bool {
        let before: Vec<(String, bool)> = self
            .items
            .iter()
            .map(|i| (i.key.clone(), i.windows.is_empty()))
            .collect();
        let mut items = vec![Item {
            kind: Kind::Start,
            key: String::new(),
            name: "Start".into(),
            windows: Vec::new(),
        }];
        self.refresh_taskbar_pins();
        for pinned in self.pins() {
            items.push(self.pinned_item(&pinned));
        }
        let mut unpinned: Vec<Item> = Vec::new();
        for window in self.tracker.app_windows() {
            let key = app_key(&window.path);
            if let Some(item) = items.iter_mut().find(|i| starts_app(&i.key, &key)) {
                item.windows.push(window);
            } else if let Some(item) = unpinned.iter_mut().find(|i| i.key == key) {
                item.windows.push(window);
            } else {
                // A sleeping Store app only shows its host, the title is the app name then
                let name = if key.ends_with(r"\applicationframehost.exe") {
                    window.title.clone()
                } else {
                    self.name_for(&window.path)
                };
                unpinned.push(Item {
                    name,
                    kind: Kind::App {
                        pinned: None,
                        launch: window.path.clone(),
                    },
                    key,
                    windows: vec![window],
                });
            }
        }
        let rank = |key: &str| {
            self.running
                .iter()
                .position(|k| k == key)
                .unwrap_or(usize::MAX)
        };
        unpinned.sort_by_key(|item| rank(&item.key));
        self.running = unpinned.iter().map(|i| i.key.clone()).collect();
        if !unpinned.is_empty() {
            items.push(Item {
                kind: Kind::Separator,
                key: "|".into(),
                name: String::new(),
                windows: Vec::new(),
            });
            items.extend(unpinned);
        }

        let names: Vec<&str> = items
            .iter()
            .filter(|i| !i.windows.is_empty())
            .map(|i| i.name.as_str())
            .collect();
        let after: Vec<(String, bool)> = items
            .iter()
            .map(|i| (i.key.clone(), i.windows.is_empty()))
            .collect();
        if after != before {
            log::info!("dock running: {}", names.join(", "));
        }
        let slots_changed =
            before.len() != after.len() || before.iter().zip(&after).any(|(a, b)| a.0 != b.0);
        self.items = items;
        slots_changed
    }

    fn target_monitor(&self) -> Monitor {
        let monitors = sys::monitors();
        let active = match self.config.display {
            DockDisplay::Primary => None,
            DockDisplay::Active => sys::foreground_monitor()
                .or_else(|| monitors.iter().copied().find(|m| *m == self.monitor)),
        };
        active.unwrap_or(monitors[0])
    }

    fn place(&mut self) {
        self.monitor = self.target_monitor();
        let scale = self.scale();
        let reserve = if self.config.auto_hide {
            0
        } else {
            ((self.metrics.panel + MARGIN) * scale).round() as i32
        };
        let bottom = self.window.reserve(&self.monitor, reserve);
        let width = (self.metrics.max_width(&self.slots()) * scale).ceil() as u32;
        let height = (self.metrics.height() * scale).ceil() as u32;
        let monitor_width = self.monitor.right - self.monitor.left;
        self.origin = (
            self.monitor.left + (monitor_width - width as i32) / 2,
            bottom - height as i32,
        );
        if self
            .target
            .as_ref()
            .is_some_and(|t| t.size() != (width, height))
        {
            self.target = None;
        }
        let icon_px = (self.metrics.icon * self.metrics.max_scale * scale)
            .ceil()
            .min(256.0) as u32;
        if icon_px != self.icon_px {
            self.icon_px = icon_px;
            self.icons.clear();
            self.bitmaps.clear();
        }
        self.render();
    }

    fn refresh(&mut self) {
        if self.drag.is_some() {
            return;
        }
        if self.rebuild() {
            self.place();
        } else {
            self.render();
        }
    }

    fn window_size(&self) -> (f32, f32) {
        let scale = self.scale();
        let (w, h) = self.target.as_ref().map_or((0, 0), LayeredTarget::size);
        (w as f32 / scale, h as f32 / scale)
    }

    fn current_layout(&self) -> Layout {
        let (width, height) = self.window_size();
        let hidden = self.metrics.panel + MARGIN + 2.0;
        let offset = (1.0 - smoothstep(self.shown)) * hidden;
        self.metrics.layout(
            &self.slots(),
            width,
            height - MARGIN * (1.0 - smoothstep(self.lowered)) + offset,
            self.hover.map(|(x, _)| x),
            self.magnify,
        )
    }

    fn hit(&self, layout: &Layout, x: f32, y: f32) -> Option<usize> {
        let half_gap = self.metrics.gap / 2.0;
        layout.slots.iter().enumerate().position(|(i, slot)| {
            self.items[i].slot() == SlotKind::Icon
                && x >= slot.rect.left - half_gap
                && x < slot.rect.right + half_gap
                && y >= slot.rect.top
                && y <= layout.panel.bottom
        })
    }

    // None outside the dock, Some(None) between the icons
    fn hovered(&self) -> Option<Option<usize>> {
        self.hover
            .map(|(x, y)| self.hit(&self.current_layout(), x, y))
    }

    fn ensure_bitmaps(&mut self, target: &LayeredTarget) {
        let paths: Vec<PathBuf> = self
            .items
            .iter()
            .filter_map(|i| i.icon_path().map(Path::to_owned))
            .collect();
        for path in paths {
            if self.bitmaps.contains_key(&path) {
                continue;
            }
            let icon_px = self.icon_px;
            let icon = self
                .icons
                .entry(path.clone())
                .or_insert_with(|| sys::icon(&path, icon_px));
            let bitmap = icon.as_ref().and_then(|icon| {
                target
                    .target()
                    .bitmap(&icon.bgra, icon.width, icon.height)
                    .inspect_err(|e| log::warn!("icon bitmap failed: {e}"))
                    .ok()
            });
            self.bitmaps.insert(path, bitmap);
        }
    }

    fn render(&mut self) {
        self.last_render = Instant::now();
        let scale = self.scale();
        if self.target.is_none() {
            let width = (self.metrics.max_width(&self.slots()) * scale).ceil() as u32;
            let height = (self.metrics.height() * scale).ceil() as u32;
            match self
                .factory
                .layered(width.max(1), height.max(1), self.monitor.dpi as f32)
            {
                Ok(target) => {
                    self.target = Some(target);
                    self.bitmaps.clear();
                }
                Err(e) => {
                    log::error!("failed to create dock surface: {e}");
                    return;
                }
            }
        }
        let Some(target) = self.target.take() else {
            return;
        };
        self.ensure_bitmaps(&target);
        self.target = Some(target);
        let Some(target) = &self.target else { return };

        let layout = self.current_layout();
        let palette = Palette::new(self.dark, self.appearance.tint_opacity);
        let result = target.draw(&self.factory, |canvas| {
            self.paint(canvas, &layout, &palette);
        });
        match result {
            Ok(()) => {
                let hwnd = self.window.window().hwnd();
                if let Err(e) = target.present(hwnd, self.origin.0, self.origin.1) {
                    log::error!("dock present failed: {e}");
                } else if !self.visible {
                    self.window.show();
                    self.visible = true;
                }
            }
            Err(DrawError::Recreate) => self.target = None,
            Err(DrawError::Other(e)) => log::error!("dock draw failed: {e}"),
        }
    }

    fn paint(&self, canvas: &Canvas, layout: &Layout, palette: &Palette) {
        let (width, height) = self.window_size();
        let panel = layout.panel;
        if self.hover.is_some() || self.drag.is_some() {
            canvas.fill_rounded_rect(
                Rect::new(panel.left, 0.0, panel.right, height),
                0.0,
                palette.hit,
            );
        }
        if self.config.auto_hide && self.shown < 1.0 {
            canvas.fill_rounded_rect(
                Rect::new(panel.left, height - REVEAL_STRIP, panel.right, height),
                0.0,
                palette.hit,
            );
        }
        if self.shown <= 0.0 {
            return;
        }
        let radius = (self.metrics.panel * 0.36).max(self.appearance.corner_radius as f32);
        let outer = Rect::new(
            panel.left - 0.5,
            panel.top - 0.5,
            panel.right + 0.5,
            panel.bottom + 0.5,
        );
        canvas.stroke_rounded_rect(outer, radius + 0.5, 1.0, palette.shadow);
        canvas.fill_rounded_rect(panel, radius, palette.base);
        canvas.fill_rounded_rect_gradient(panel, radius, &palette.sheen);
        let rim = Rect::new(
            panel.left + 0.5,
            panel.top + 0.5,
            panel.right - 0.5,
            panel.bottom - 0.5,
        );
        canvas.stroke_rounded_rect_gradient(rim, radius - 0.5, 1.0, &palette.rim);

        for (index, (item, slot)) in self.items.iter().zip(&layout.slots).enumerate() {
            let dragged = self.drag.is_some_and(|d| d.index == index);
            match &item.kind {
                Kind::Separator => canvas.fill_rounded_rect(slot.rect, 0.5, palette.separator),
                Kind::Start => self.draw_start(canvas, slot.rect),
                Kind::App { .. } if !dragged => {
                    let lift = match &self.hop {
                        Some(hop) if hop.key == item.key => {
                            hop_lift(hop.laps()) * self.metrics.inset.min(HOP_HEIGHT)
                        }
                        _ => 0.0,
                    };
                    let rect = self.sharp(slot.rect);
                    let rect =
                        Rect::new(rect.left, rect.top - lift, rect.right, rect.bottom - lift);
                    self.draw_icon(canvas, item, rect, 1.0);
                }
                Kind::App { .. } => {}
            }
            if !item.windows.is_empty() && !dragged {
                let (cx, _) = slot.rect.center();
                let dot = (self.metrics.inset / 2.0).max(3.0);
                canvas.fill_circle(cx, panel.bottom - dot, 1.75, palette.dot);
            }
        }

        if let Some(drag) = self.drag {
            let half = self.metrics.icon / 2.0;
            let x = drag.x.clamp(half, width - half);
            let y = drag.y.clamp(LABEL_HEIGHT + half, height - half);
            let rect = Rect::new(x - half, y - half, x + half, y + half);
            let item = &self.items[drag.index];
            self.draw_icon(
                canvas,
                item,
                self.sharp(rect),
                if drag.out { 0.5 } else { 1.0 },
            );
            if drag.out {
                self.draw_label(canvas, "Remove", rect, width, palette);
            }
            return;
        }
        if let Some((x, y)) = self.hover {
            if let Some(index) = self.hit(layout, x, y) {
                let item = &self.items[index];
                self.draw_label(canvas, &item.name, layout.slots[index].rect, width, palette);
            }
        }
    }

    fn draw_label(&self, canvas: &Canvas, text: &str, icon: Rect, width: f32, palette: &Palette) {
        if text.is_empty() {
            return;
        }
        let w = self.factory.text_width(&self.label_font, text) + 24.0;
        let (cx, _) = icon.center();
        let left = (cx - w / 2.0).clamp(2.0, (width - w - 2.0).max(2.0));
        let rect = Rect::new(left, icon.top - 32.0, left + w, icon.top - 8.0);
        let radius = (rect.bottom - rect.top) / 2.0;
        canvas.fill_rounded_rect(rect, radius, palette.label);
        canvas.stroke_rounded_rect(rect, radius, 1.0, palette.label_rim);
        canvas.text(&self.label_font, text, rect, palette.label_text);
    }

    fn draw_start(&self, canvas: &Canvas, rect: Rect) {
        let size = rect.width();
        canvas.fill_rounded_rect(rect, size * 0.22, Color::rgba(0.0, 0.47, 0.83, 1.0));
        let (cx, cy) = rect.center();
        let q = size * 0.2;
        let gap = q * 0.18;
        for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            let x = cx + dx * (gap / 2.0 + q / 2.0);
            let y = cy + dy * (gap / 2.0 + q / 2.0);
            canvas.fill_rounded_rect(
                Rect::new(x - q / 2.0, y - q / 2.0, x + q / 2.0, y + q / 2.0),
                q * 0.15,
                Color::rgba(1.0, 1.0, 1.0, 1.0),
            );
        }
    }

    // An icon in its full size goes on whole pixels, in between them it would get blurry
    fn sharp(&self, rect: Rect) -> Rect {
        let scale = self.scale();
        let size = self.icon_px as f32;
        if (rect.width() * scale - size).abs() >= 1.0 {
            return rect;
        }
        let left = (rect.left * scale).round();
        let top = (rect.bottom * scale).round() - size;
        Rect::new(
            left / scale,
            top / scale,
            (left + size) / scale,
            (top + size) / scale,
        )
    }

    fn draw_icon(&self, canvas: &Canvas, item: &Item, rect: Rect, opacity: f32) {
        let bitmap = item
            .icon_path()
            .and_then(|p| self.bitmaps.get(p))
            .and_then(Option::as_ref);
        match bitmap {
            Some(bitmap) => canvas.bitmap(bitmap, rect, opacity),
            None => {
                let size = rect.width();
                let color = if self.dark { 0.45 } else { 0.7 };
                canvas.fill_rounded_rect(
                    rect,
                    size * 0.22,
                    Color::rgba(color, color, color, opacity),
                );
                let inner = Rect::new(
                    rect.left + size * 0.25,
                    rect.top + size * 0.28,
                    rect.right - size * 0.25,
                    rect.bottom - size * 0.28,
                );
                canvas.stroke_rounded_rect(
                    inner,
                    size * 0.05,
                    (size * 0.05).max(1.0),
                    Color::rgba(1.0, 1.0, 1.0, opacity),
                );
            }
        }
    }

    fn with_start(&self) -> bool {
        self.start_open && self.config.show_with_start && self.config.auto_hide
    }

    // The Start menu ends just above the bottom edge and covers the dock there, so it moves down to the edge
    fn lowered_target(&self) -> f32 {
        if self.with_start() {
            1.0
        } else {
            0.0
        }
    }

    fn targets(&self) -> (f32, f32) {
        let magnify = if self.config.magnification && self.hover.is_some() {
            1.0
        } else {
            0.0
        };
        let shown = if self.reveal || self.with_start() || self.drag.is_some() {
            1.0
        } else {
            0.0
        };
        (magnify, shown)
    }

    fn kick(&mut self) {
        let (magnify, shown) = self.targets();
        if !sys::motion_allowed(self.appearance.reduce_motion) {
            self.magnify = magnify;
            self.shown = shown;
            self.lowered = self.lowered_target();
            self.hop = None;
        } else if magnify != self.magnify
            || shown != self.shown
            || self.lowered != self.lowered_target()
            || self.hop.is_some()
        {
            self.start_timer();
        }
        self.render();
    }

    fn start_timer(&mut self) {
        if self.frames.is_none() {
            self.last_tick = Instant::now();
            self.frames = sys::FrameClock::start(self.window.window().hwnd(), ANIM_TIMER)
                .inspect_err(|e| log::error!("dock animation failed: {e}"))
                .ok();
        }
    }

    // A fast mouse reports up to 1000 moves a second, so moves within one frame are drawn together by the timer
    fn kick_move(&mut self) {
        if self.frames.is_some() || self.last_render.elapsed() < MIN_FRAME {
            self.start_timer();
        } else {
            self.kick();
        }
    }

    fn animate(&mut self) {
        let now = Instant::now();
        let dt = if sys::motion_allowed(self.appearance.reduce_motion) {
            (now - self.last_tick).as_secs_f32().min(0.05)
        } else {
            f32::INFINITY
        };
        self.last_tick = now;
        let (magnify, shown) = self.targets();
        self.magnify = approach(self.magnify, magnify, dt / MAGNIFY_SECS);
        self.shown = approach(self.shown, shown, dt / SLIDE_SECS);
        let lowered = self.lowered_target();
        self.lowered = approach(self.lowered, lowered, dt / SLIDE_SECS);
        let hidden = self.shown <= 0.0;
        let items = &self.items;
        self.hop.take_if(|hop| {
            let open = items
                .iter()
                .any(|i| i.key == hop.key && !i.windows.is_empty());
            hidden || !hop.goes_on(hop.laps() as u32, open)
        });
        let settled = self.magnify == magnify && self.shown == shown && self.lowered == lowered;
        if settled && self.hop.is_none() {
            self.frames = None;
        }
        self.render();
        if let Some(frames) = &self.frames {
            frames.frame_done();
        }
    }

    fn dips(&self, x: i32, y: i32) -> (f32, f32) {
        let scale = self.scale();
        (x as f32 / scale, y as f32 / scale)
    }

    fn inside(&self, x: f32, y: f32) -> bool {
        let (width, height) = self.window_size();
        x >= 0.0 && y >= 0.0 && x < width && y < height
    }

    fn mouse_gone(&mut self) {
        self.hover = None;
        if self.config.auto_hide {
            self.window.window().set_timer(HIDE_TIMER, HIDE_DELAY_MS);
        }
    }

    pub fn handle(&mut self, event: Event, owner: HWND) -> Option<Action> {
        match event {
            Event::WindowsChanged => self.refresh(),
            Event::DisplayChanged => self.place(),
            Event::Foreground => {
                let active = self.config.display == DockDisplay::Active;
                if active && self.drag.is_none() && self.target_monitor() != self.monitor {
                    self.place();
                }
                let start_open = sys::start_menu_open();
                if start_open != self.start_open {
                    self.start_open = start_open;
                    self.kick();
                }
            }
            Event::ThemeChanged => {
                self.dark = theme::is_dark(self.appearance.theme);
                self.render();
            }
            Event::Dock(input) => return self.input(input, owner),
            _ => {}
        }
        None
    }

    fn input(&mut self, input: Input, owner: HWND) -> Option<Action> {
        match input {
            Input::Move { x, y } => {
                let (x, y) = self.dips(x, y);
                let before = (self.hovered(), self.reveal);
                self.hover = Some((x, y));
                self.reveal = true;
                self.window.window().kill_timer(HIDE_TIMER);
                self.update_drag(x, y);
                let follows_mouse = self.config.magnification || self.drag.is_some();
                if follows_mouse || before != (self.hovered(), self.reveal) {
                    self.kick_move();
                }
            }
            Input::Leave => {
                if self.press.is_none() && self.drag.is_none() {
                    self.mouse_gone();
                    self.kick();
                }
            }
            Input::Down { x, y } => {
                let (x, y) = self.dips(x, y);
                self.press =
                    self.hit(&self.current_layout(), x, y)
                        .map(|index| Press { index, x, y });
            }
            Input::Up { x, y } => {
                let (x, y) = self.dips(x, y);
                let action = if let Some(drag) = self.drag.take() {
                    self.press = None;
                    self.finish_drag(drag)
                } else if let Some(press) = self.press.take() {
                    let hit = self.hit(&self.current_layout(), x, y) == Some(press.index);
                    if hit && self.click(press.index) {
                        self.hop(self.items[press.index].key.clone());
                    }
                    None
                } else {
                    None
                };
                if !self.inside(x, y) {
                    self.mouse_gone();
                }
                self.kick();
                return action;
            }
            Input::CaptureLost => {
                self.press = None;
                if self.drag.take().is_some() {
                    self.rebuild();
                    self.mouse_gone();
                    self.kick();
                }
            }
            Input::Menu { x, y } => {
                let (x, y) = self.dips(x, y);
                let layout = self.current_layout();
                let index = self.hit(&layout, x, y)?;
                let action = self.context_menu(index, &layout, owner);
                self.mouse_gone();
                self.refresh();
                self.kick();
                return action;
            }
            Input::Timer(ANIM_TIMER) => self.animate(),
            Input::Timer(HIDE_TIMER) => {
                self.window.window().kill_timer(HIDE_TIMER);
                if self.hover.is_none() && self.drag.is_none() {
                    self.reveal = false;
                    self.kick();
                }
            }
            Input::Timer(_) | Input::Key(_) | Input::Deactivated => {}
            Input::AppBar { notification, flag } => match notification {
                ABN_POSCHANGED if !sys::hold_placement() => self.place(),
                ABN_FULLSCREENAPP => self.window.set_topmost(!flag),
                _ => {}
            },
        }
        None
    }

    fn pins(&self) -> Vec<PinnedApp> {
        if self.config.taskbar_pins {
            self.taskbar_pins.1.clone()
        } else {
            self.config.pinned.clone()
        }
    }

    // Window changes drive this, so the shortcut folder is read at most every few seconds and never while idle
    fn refresh_taskbar_pins(&mut self) {
        if !self.config.taskbar_pins
            || self
                .taskbar_pins
                .0
                .is_some_and(|at| at.elapsed() < PIN_REFRESH)
        {
            return;
        }
        let pins = taskbar_pins::taskbar_pins()
            .into_iter()
            .map(|path| PinnedApp { path, args: None })
            .collect();
        self.taskbar_pins = (Some(Instant::now()), pins);
    }

    fn pinned_range(&self) -> std::ops::Range<usize> {
        1..1 + self.pins().len()
    }

    fn update_drag(&mut self, x: f32, y: f32) {
        if self.drag.is_none() {
            let Some(press) = self.press else { return };
            let moved = (x - press.x).hypot(y - press.y) > DRAG_THRESHOLD;
            if !moved || !self.pinned_range().contains(&press.index) {
                return;
            }
            self.drag = Some(Drag {
                index: press.index,
                x,
                y,
                out: false,
            });
        }
        let Some(mut drag) = self.drag else { return };
        let (width, height) = self.window_size();
        drag.x = x;
        drag.y = y;
        drag.out = y < height - MARGIN - self.metrics.panel - self.metrics.icon;

        // Reorder by where the cursor sits among the other pinned items' resting centers
        let base = self.metrics.layout(&self.slots(), width, height, None, 0.0);
        let range = self.pinned_range();
        let from = drag.index;
        let to = range.start
            + range
                .clone()
                .filter(|i| *i != from && base.slots[*i].rect.center().0 < x)
                .count();
        if to != from {
            let item = self.items.remove(from);
            self.items.insert(to, item);
            drag.index = to;
        }
        self.drag = Some(drag);
    }

    fn pinned_list(&self) -> Vec<PinnedApp> {
        self.items
            .iter()
            .filter_map(Item::pinned)
            .cloned()
            .collect()
    }

    // Editing the dock by hand ends the sync with the taskbar, keeping what is shown
    fn save_pinned(&mut self, pinned: Vec<PinnedApp>) -> Option<Action> {
        if pinned == self.pins() {
            return None;
        }
        self.config.taskbar_pins = false;
        self.config.pinned = pinned.clone();
        if self.rebuild() {
            self.place();
        }
        Some(Action::SavePinned(pinned))
    }

    fn finish_drag(&mut self, drag: Drag) -> Option<Action> {
        let mut pinned = self.pinned_list();
        if drag.out {
            let removed = self.items[drag.index].pinned().cloned();
            pinned.retain(|p| Some(p) != removed.as_ref());
            log::info!("dock: removed {}", self.items[drag.index].name);
        }
        let action = self.save_pinned(pinned);
        if action.is_none() {
            self.rebuild();
        }
        action
    }

    fn hop(&mut self, key: String) {
        self.hop = Some(Hop {
            key,
            start: Instant::now(),
            landed: 0,
        });
    }

    // Returns true when a window opens or comes to the front
    fn click(&mut self, index: usize) -> bool {
        let item = &self.items[index];
        let Kind::App { pinned, launch } = &item.kind else {
            if item.kind == Kind::Start {
                sys::open_start();
            }
            return false;
        };
        if item.windows.is_empty() {
            let args = pinned.as_ref().and_then(|p| p.args.as_deref());
            log::info!("dock: launching {}", item.name);
            sys::launch(launch, args);
            return true;
        }
        let foreground = sys::foreground_root();
        // Windows can keep a window in front after it was minimized, the next click has to bring it back
        let active = foreground
            .is_some_and(|fg| item.windows.iter().any(|w| w.hwnd == fg) && !sys::is_minimized(fg));
        match (active, self.config.foreground_click) {
            (true, ClickAction::Minimize) => {
                let open = |w: &&AppWindow| !sys::is_minimized(w.hwnd);
                for window in item.windows.iter().filter(open) {
                    sys::minimize_window(window.hwnd);
                }
                false
            }
            (true, ClickAction::Activate) => {
                let last = item.windows.last().filter(|_| item.windows.len() > 1);
                if let Some(last) = last {
                    sys::activate_window(last.hwnd);
                }
                last.is_some()
            }
            (false, _) => {
                let window = item
                    .windows
                    .iter()
                    .find(|w| !sys::is_minimized(w.hwnd))
                    .unwrap_or(&item.windows[0]);
                sys::activate_window(window.hwnd);
                true
            }
        }
    }

    fn context_menu(&mut self, index: usize, layout: &Layout, owner: HWND) -> Option<Action> {
        let scale = self.scale();
        let rect = layout.slots[index].rect;
        let x = self.origin.0 + (rect.center().0 * scale) as i32;
        let y = self.origin.1 + (layout.panel.top * scale) as i32 - 4;
        let item = self.items[index].clone();
        let action = |id, label| MenuItem::Action {
            id,
            label,
            checked: false,
        };
        let Kind::App { pinned, launch } = &item.kind else {
            let items = [action(MENU_SETTINGS, "Dock Settings...")];
            let choice = sys::popup_menu(owner, x, y, &items, None, true)
                .ok()
                .flatten();
            return (choice == Some(MENU_SETTINGS)).then_some(Action::OpenSettings);
        };
        let foreground = sys::foreground_root();
        let titles: Vec<String> = item
            .windows
            .iter()
            .map(|w| {
                let mut title: String = w.title.chars().take(60).collect();
                if title.len() < w.title.len() {
                    title.push_str("...");
                }
                title
            })
            .collect();
        let mut items: Vec<MenuItem> = item
            .windows
            .iter()
            .zip(&titles)
            .enumerate()
            .map(|(i, (w, title))| MenuItem::Action {
                id: MENU_WINDOW + i as u32,
                label: title,
                checked: Some(w.hwnd) == foreground,
            })
            .collect();
        if !items.is_empty() {
            items.push(MenuItem::Separator);
        }
        items.push(action(MENU_OPEN, "Open"));
        items.push(action(
            MENU_PIN,
            if pinned.is_some() {
                "Remove from Dock"
            } else {
                "Keep in Dock"
            },
        ));
        if !item.windows.is_empty() {
            items.push(MenuItem::Separator);
            items.push(action(MENU_QUIT, "Quit"));
        }
        let choice = sys::popup_menu(owner, x, y, &items, None, true)
            .inspect_err(|e| log::error!("dock menu failed: {e}"))
            .ok()
            .flatten()?;
        match choice {
            MENU_OPEN => {
                let args = pinned.as_ref().and_then(|p| p.args.as_deref());
                sys::launch(launch, args);
            }
            MENU_PIN => {
                let mut list = self.pins();
                match pinned {
                    Some(pinned) => list.retain(|p| p != pinned),
                    None => list.push(PinnedApp {
                        path: launch.clone(),
                        args: None,
                    }),
                }
                return self.save_pinned(list);
            }
            MENU_QUIT => {
                for window in &item.windows {
                    sys::close_window(window.hwnd);
                }
            }
            id if id >= MENU_WINDOW => {
                if let Some(window) = item.windows.get((id - MENU_WINDOW) as usize) {
                    sys::activate_window(window.hwnd);
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> Metrics {
        Metrics::new(&DockConfig::default())
    }

    fn slots() -> Vec<SlotKind> {
        let mut slots = vec![SlotKind::Icon; 6];
        slots.push(SlotKind::Separator);
        slots.extend([SlotKind::Icon; 3]);
        slots
    }

    #[test]
    fn expands_environment_variables() {
        std::env::set_var("VERRE_TEST_DIR", r"C:\Apps");
        assert_eq!(expand_env(r"%VERRE_TEST_DIR%\a.exe"), r"C:\Apps\a.exe");
        assert_eq!(expand_env(r"%VERRE_NOPE%\a.exe"), r"%VERRE_NOPE%\a.exe");
        assert_eq!(expand_env("100% sure"), "100% sure");
        assert_eq!(expand_env("plain"), "plain");
    }

    #[test]
    fn updater_pins_match_the_running_app() {
        let pinned = r"c:\apps\discord\update.exe";
        assert!(starts_app(pinned, r"c:\apps\discord\app-1.0.9\discord.exe"));
        let starter = r"c:\apps\discord\discord.exe";
        assert!(starts_app(
            starter,
            r"c:\apps\discord\app-1.0.9\discord.exe"
        ));
        assert!(!starts_app(pinned, r"c:\apps\slack\app-4.1\slack.exe"));
        assert!(!starts_app(pinned, r"c:\apps\discord\tool.exe"));
        assert!(starts_app(r"c:\a.exe", r"c:\a.exe"));
        assert!(!starts_app("", r"c:\a.exe"));
    }

    #[test]
    fn hop_lands_when_the_window_is_open() {
        let hop = || Hop {
            key: String::new(),
            start: Instant::now(),
            landed: 0,
        };
        assert!(hop().goes_on(0, true));
        assert!(!hop().goes_on(1, true));
        let mut waiting = hop();
        assert!(waiting.goes_on(1, false));
        assert!(waiting.goes_on(1, true));
        assert!(!waiting.goes_on(2, true));
        assert!(!hop().goes_on(MAX_HOPS, false));
        assert_eq!((hop_lift(0.0), hop_lift(0.5)), (0.0, 1.0));
    }

    #[test]
    fn falloff_is_one_at_center_and_zero_outside() {
        assert_eq!(falloff(0.0), 1.0);
        assert!(falloff(0.5) > 0.4 && falloff(0.5) < 0.6);
        assert_eq!(falloff(1.0), 0.0);
        assert_eq!(falloff(3.0), 0.0);
    }

    #[test]
    fn resting_layout_is_centered() {
        let m = metrics();
        let slots = slots();
        let layout = m.layout(&slots, 1000.0, 100.0, None, 0.0);
        assert!((layout.panel.left + layout.panel.right - 1000.0).abs() < 0.01);
        assert!((layout.panel.width() - m.base_width(&slots)).abs() < 0.01);
        assert!(layout.slots.iter().all(|s| s.scale == 1.0));
        assert_eq!(layout.panel.bottom, 100.0);
        assert_eq!(layout.slots[0].rect.bottom, 100.0 - m.inset);
    }

    #[test]
    fn magnification_peaks_under_cursor_and_fits_window() {
        let m = metrics();
        let slots = slots();
        let width = m.max_width(&slots);
        let rest = m.layout(&slots, width, 100.0, None, 0.0);
        let hover = rest.slots[3].rect.center().0;
        let layout = m.layout(&slots, width, 100.0, Some(hover), 1.0);
        let peak = layout.slots[3].scale;
        assert!((peak - m.max_scale).abs() < 0.01);
        assert!(layout.slots.iter().all(|s| s.scale <= peak));
        for step in 0..=100 {
            let x = width * step as f32 / 100.0;
            let layout = m.layout(&slots, width, 100.0, Some(x), 1.0);
            assert!(layout.panel.left >= 0.0 && layout.panel.right <= width);
        }
    }

    #[test]
    fn no_magnification_when_disabled() {
        let config = DockConfig {
            magnification: false,
            ..DockConfig::default()
        };
        let m = Metrics::new(&config);
        let layout = m.layout(&slots(), 1000.0, 100.0, Some(500.0), 1.0);
        assert!(layout.slots.iter().all(|s| s.scale == 1.0));
        assert_eq!(m.max_width(&slots()), m.base_width(&slots()));
    }

    #[test]
    fn approach_clamps_at_target() {
        assert_eq!(approach(0.0, 1.0, 0.4), 0.4);
        assert_eq!(approach(0.8, 1.0, 0.4), 1.0);
        assert_eq!(approach(0.3, 0.0, 0.4), 0.0);
    }
}
