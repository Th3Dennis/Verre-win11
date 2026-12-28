mod control_center;
mod dock;
mod menubar;
mod sys;
mod taskbar;
mod tray_panel;
pub mod weather;
mod widgets;

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use control_center::ControlCenter;
use dock::Dock;
use menubar::MenuBar;
use sys::{Event, MenuItem};
use tray_panel::TrayPanel;
use verre_core::config::Config;
use verre_core::hotkey;
use verre_core::ipc::{self, Message};
use widgets::Widgets;

pub use sys::SingleInstance;

pub const WIDGET_ZOOM: std::ops::RangeInclusive<f32> = widgets::MIN_ZOOM..=widgets::MAX_ZOOM;

#[derive(Debug, thiserror::Error)]
pub enum ShellError {
    #[error("win32 call failed: {0}")]
    Win32(#[from] windows::core::Error),
}

const MENU_SETTINGS: u32 = 1;
const MENU_TOGGLE: u32 = 2;
const MENU_RESTORE: u32 = 3;
const MENU_QUIT: u32 = 4;
const MENU_LOCK_WIDGETS: u32 = 5;
const HOTKEY_CONTROL_CENTER: i32 = 1;

struct Shell {
    config_path: PathBuf,
    config: Config,
    bar: Option<MenuBar>,
    dock: Option<Dock>,
    control_center: Option<ControlCenter>,
    widgets: Option<Widgets>,
    tray_host: Option<sys::TrayHost>,
    tray_panel: Option<TrayPanel>,
    hotkey: Option<(String, Option<sys::HotkeyRegistration>)>,
    taskbar: taskbar::Taskbar,
    tray: sys::Tray,
    window: sys::MessageWindow,
    _foreground: sys::ForegroundHook,
}

impl Shell {
    fn handle(&mut self, event: Event) {
        match event {
            Event::Ipc(Message::ConfigChanged) => {
                self.reload();
                self.apply();
            }
            Event::Ipc(Message::Enable) => self.set_enabled(true),
            Event::Ipc(Message::Disable) => self.set_enabled(false),
            Event::Ipc(Message::Quit) => sys::quit(),
            Event::Ipc(Message::ToggleControlCenter) | Event::Hotkey(HOTKEY_CONTROL_CENTER) => {
                self.toggle_control_center()
            }
            Event::Hotkey(_) => {}
            Event::WidgetsReady
            | Event::WidgetTimer(_)
            | Event::WidgetMoved(_)
            | Event::WidgetZoom(_)
            | Event::WidgetMenu { .. } => self.widgets_event(event),
            Event::TrayChanged | Event::TrayPanel(_) => {
                let order = self.tray_panel.as_mut().and_then(|p| p.handle(event));
                if let Some(order) = order {
                    self.save_tray_order(order);
                }
            }
            Event::Panel(_) | Event::ControlsChanged => {
                if let Some(center) = &mut self.control_center {
                    center.handle(event);
                }
            }
            Event::TaskbarCreated => {
                log::info!("taskbar recreated by Explorer");
                self.taskbar.reapply();
                if !self.tray.show() {
                    log::error!("failed to add tray icon after taskbar restart");
                }
                // AppBar registrations die with Explorer, so register both bars again
                self.bar = None;
                self.dock = None;
                self.tray_host = None;
                self.apply();
            }
            Event::TaskbarShown => {
                self.taskbar.hide_again();
                if let Some(host) = &self.tray_host {
                    host.raise();
                }
            }
            Event::TrayMenu { x, y } => self.tray_menu(x, y),
            event => {
                let owner = self.window.hwnd();
                let for_dock = matches!(
                    event,
                    Event::Dock(_)
                        | Event::WindowsChanged
                        | Event::DisplayChanged
                        | Event::ThemeChanged
                        | Event::Foreground
                );
                let for_bar = !matches!(event, Event::Dock(_) | Event::WindowsChanged);
                if for_bar {
                    let action = self.bar.as_mut().and_then(|bar| bar.handle(event, owner));
                    match action {
                        Some(menubar::Action::OpenSettings) => open_settings(),
                        Some(menubar::Action::ControlCenter) => self.toggle_control_center(),
                        Some(menubar::Action::Status(status, anchor)) => {
                            match &mut self.control_center {
                                Some(center) => center.toggle_status(status, anchor),
                                None => self.toggle_control_center(),
                            }
                        }
                        Some(menubar::Action::Tray(anchor)) => {
                            if let Some(panel) = &mut self.tray_panel {
                                panel.toggle(anchor);
                            }
                        }
                        None => {}
                    }
                }
                if for_dock {
                    match self
                        .dock
                        .as_mut()
                        .and_then(|dock| dock.handle(event, owner))
                    {
                        Some(dock::Action::OpenSettings) => open_settings_at(Some("dock")),
                        Some(dock::Action::SavePinned(pinned)) => self.save_pinned(pinned),
                        None => {}
                    }
                }
                if let Some(center) = &mut self.control_center {
                    center.handle(event);
                }
                self.widgets_event(event);
                if let Some(panel) = &mut self.tray_panel {
                    panel.handle(event);
                }
                if event == Event::Foreground {
                    if let Some(host) = &self.tray_host {
                        host.raise();
                    }
                }
            }
        }
    }

    fn widgets_event(&mut self, event: Event) {
        let Some(change) = self.widgets.as_mut().and_then(|w| w.handle(event)) else {
            return;
        };
        if let widgets::Change::Menu { x, y } = change {
            self.widget_menu(x, y);
            return;
        }
        self.reload();
        match &change {
            widgets::Change::Moved(positions) => {
                for &(kind, position) in positions {
                    widgets::store_position(&mut self.config.widgets, kind, position);
                }
            }
            widgets::Change::Zoomed(scale) => self.config.widgets.scale = *scale,
            widgets::Change::Menu { .. } => {}
        }
        if let Err(e) = self.config.save(&self.config_path) {
            log::error!("failed to save config: {e}");
        }
        if matches!(change, widgets::Change::Zoomed(_)) {
            if let Some(widgets) = &mut self.widgets {
                widgets.apply_config(&self.config);
            }
        }
    }

    fn widget_menu(&mut self, x: i32, y: i32) {
        let items = [
            MenuItem::Action {
                id: MENU_LOCK_WIDGETS,
                label: "Lock widgets",
                checked: false,
            },
            MenuItem::Separator,
            MenuItem::Action {
                id: MENU_SETTINGS,
                label: "Widget settings",
                checked: false,
            },
        ];
        match sys::popup_menu(self.window.hwnd(), x, y, &items, None, false) {
            Ok(Some(MENU_LOCK_WIDGETS)) => {
                self.reload();
                self.config.widgets.locked = true;
                if let Err(e) = self.config.save(&self.config_path) {
                    log::error!("failed to save config: {e}");
                }
                if let Some(widgets) = &mut self.widgets {
                    widgets.apply_config(&self.config);
                }
            }
            Ok(Some(MENU_SETTINGS)) => open_settings_at(Some("widgets")),
            Ok(_) => {}
            Err(e) => log::error!("widget menu failed: {e}"),
        }
    }

    fn toggle_control_center(&mut self) {
        match &mut self.control_center {
            Some(center) => center.toggle(),
            None => sys::press_win_with('A'),
        }
    }

    fn register_hotkey(&mut self) {
        let text = &self.config.hotkeys.control_center;
        if self
            .hotkey
            .as_ref()
            .is_some_and(|(current, _)| current == text)
        {
            return;
        }
        self.hotkey = None;
        let registration = match hotkey::parse(text) {
            Ok(key) => {
                let registration = sys::HotkeyRegistration::register(
                    self.window.hwnd(),
                    HOTKEY_CONTROL_CENTER,
                    key.modifiers,
                    key.key,
                );
                if registration.is_none() {
                    log::warn!("hotkey {text} is already taken by another app");
                }
                registration
            }
            Err(e) => {
                log::warn!("invalid control centre hotkey {text}: {e}");
                None
            }
        };
        self.hotkey = Some((text.clone(), registration));
    }

    fn save_pinned(&mut self, pinned: Vec<verre_core::config::PinnedApp>) {
        self.reload();
        self.config.dock.pinned = pinned;
        self.config.dock.taskbar_pins = false;
        if let Err(e) = self.config.save(&self.config_path) {
            log::error!("failed to save config: {e}");
        }
    }

    fn save_tray_order(&mut self, order: Vec<String>) {
        self.reload();
        self.config.menubar.tray_order = order;
        if let Err(e) = self.config.save(&self.config_path) {
            log::error!("failed to save config: {e}");
        }
    }

    fn reload(&mut self) {
        match Config::load_or_create(&self.config_path) {
            Ok(config) => {
                self.config = config;
                log::info!("config reloaded");
            }
            Err(e) => log::error!("failed to reload config: {e}"),
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        self.reload();
        if self.config.general.enabled != enabled {
            self.config.general.enabled = enabled;
            if let Err(e) = self.config.save(&self.config_path) {
                log::error!("failed to save config: {e}");
            }
        }
        self.apply();
    }

    fn apply(&mut self) {
        log::set_max_level(self.config.general.log_level);
        let enabled = self.config.general.enabled;
        log::info!("skin {}", if enabled { "enabled" } else { "disabled" });
        self.tray
            .set_tip(if enabled { "Verre" } else { "Verre (off)" });

        if enabled {
            self.taskbar.hide();
        } else {
            self.taskbar.show();
        }

        if enabled && self.config.menubar.enabled {
            let result = match &mut self.bar {
                Some(bar) => bar.apply_config(&self.config),
                None => MenuBar::new(&self.config).map(|bar| self.bar = Some(bar)),
            };
            if let Err(e) = result {
                log::error!("menu bar failed: {e}");
            }
        } else if self.bar.take().is_some() {
            log::info!("menu bar hidden");
        }

        let tray = enabled && self.config.menubar.enabled && self.config.menubar.show_tray;
        if tray && self.tray_host.is_none() {
            match sys::TrayHost::start() {
                Ok(host) => {
                    self.tray_host = Some(host);
                    // Our own icon goes through the new host too
                    self.tray.show();
                }
                Err(e) => log::error!("tray host failed: {e}"),
            }
        } else if !tray {
            self.tray_host = None;
        }
        if tray {
            let result = match &mut self.tray_panel {
                Some(panel) => panel.apply_config(&self.config),
                None => TrayPanel::new(&self.config).map(|p| self.tray_panel = Some(p)),
            };
            if let Err(e) = result {
                log::error!("tray panel failed: {e}");
            }
        } else {
            self.tray_panel = None;
        }

        if enabled && self.config.control_center.enabled {
            let result = match &mut self.control_center {
                Some(center) => center.apply_config(&self.config),
                None => ControlCenter::new(&self.config).map(|c| self.control_center = Some(c)),
            };
            if let Err(e) = result {
                log::error!("control centre failed: {e}");
            }
            self.register_hotkey();
        } else {
            self.control_center = None;
            self.hotkey = None;
        }
        let hotkey_taken = self
            .hotkey
            .as_ref()
            .is_some_and(|(_, registration)| registration.is_none());
        if hotkey_taken {
            self.tray
                .set_tip("Verre (Control Centre hotkey unavailable)");
        }

        if enabled && self.config.widgets.enabled {
            let result = match &mut self.widgets {
                Some(widgets) => {
                    widgets.apply_config(&self.config);
                    Ok(())
                }
                None => Widgets::new(&self.config).map(|w| self.widgets = Some(w)),
            };
            if let Err(e) = result {
                log::error!("widgets failed: {e}");
            }
        } else if self.widgets.take().is_some() {
            log::info!("widgets hidden");
        }

        if enabled && self.config.dock.enabled {
            let result = match &mut self.dock {
                Some(dock) => dock.apply_config(&self.config),
                None => Dock::new(&self.config).map(|dock| self.dock = Some(dock)),
            };
            if let Err(e) = result {
                log::error!("dock failed: {e}");
            }
        } else if self.dock.take().is_some() {
            log::info!("dock hidden");
        }
    }

    fn tray_menu(&mut self, x: i32, y: i32) {
        let items = [
            MenuItem::Action {
                id: MENU_SETTINGS,
                label: "Settings",
                checked: false,
            },
            MenuItem::Separator,
            MenuItem::Action {
                id: MENU_TOGGLE,
                label: "Skin enabled",
                checked: self.config.general.enabled,
            },
            MenuItem::Action {
                id: MENU_RESTORE,
                label: "Restore Windows taskbar",
                checked: false,
            },
            MenuItem::Separator,
            MenuItem::Action {
                id: MENU_QUIT,
                label: "Quit Verre",
                checked: false,
            },
        ];
        let choice =
            match sys::popup_menu(self.window.hwnd(), x, y, &items, Some(MENU_SETTINGS), false) {
                Ok(choice) => choice,
                Err(e) => {
                    log::error!("tray menu failed: {e}");
                    return;
                }
            };
        match choice {
            Some(MENU_SETTINGS) => open_settings(),
            Some(MENU_TOGGLE) => self.set_enabled(!self.config.general.enabled),
            Some(MENU_RESTORE) => self.taskbar.show(),
            Some(MENU_QUIT) => sys::quit(),
            _ => {}
        }
    }
}

fn spawn_self(args: &[&str]) -> io::Result<()> {
    Command::new(std::env::current_exe()?).args(args).spawn()?;
    Ok(())
}

fn open_settings() {
    open_settings_at(None);
}

fn open_settings_at(section: Option<&str>) {
    let args: Vec<&str> = std::iter::once("--settings").chain(section).collect();
    if let Err(e) = spawn_self(&args) {
        log::error!("failed to open settings: {e}");
    }
}

pub fn run(config_path: &Path, config: Config) -> Result<(), ShellError> {
    let Some(_instance) = SingleInstance::acquire(ipc::SINGLE_INSTANCE_MUTEX)? else {
        log::info!("shell already running, exiting");
        return Ok(());
    };
    taskbar::recover_unclean_exit();
    sys::install_crash_handler(|| {
        taskbar::restore();
    });
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        sys::run_crash_handler();
        default_hook(info);
    }));
    sys::init_com();
    let window = sys::MessageWindow::create(ipc::MSG_WINDOW_CLASS)?;
    let icon_size = window.small_icon_size();
    let rgba = verre_render::icon::logo_rgba(icon_size);
    let tray = sys::Tray::new(window.hwnd(), &rgba, icon_size, "Verre")?;
    // Fails when Explorer is not up yet; TaskbarCreated adds the icon later
    if !tray.show() {
        log::warn!("tray icon not added yet, waiting for the taskbar");
    }
    let mut shell = Shell {
        config_path: config_path.to_owned(),
        config,
        bar: None,
        dock: None,
        control_center: None,
        widgets: None,
        tray_host: None,
        tray_panel: None,
        hotkey: None,
        taskbar: taskbar::Taskbar::default(),
        tray,
        window,
        _foreground: sys::ForegroundHook::install(),
    };
    shell.apply();
    log::info!("shell started");

    while sys::pump() {
        while let Some(event) = sys::next_event() {
            shell.handle(event);
        }
    }
    log::info!("shell stopped");
    Ok(())
}

pub fn restore() -> Result<(), ShellError> {
    taskbar::restore();
    Ok(())
}

pub fn is_running() -> bool {
    sys::window_exists(ipc::MSG_WINDOW_CLASS)
}

pub fn send(message: Message) -> bool {
    sys::post_message(ipc::MSG_WINDOW_CLASS, message)
}

pub fn start() -> io::Result<()> {
    spawn_self(&[])
}

// Registers and releases the combination right away to see whether another app owns it
pub fn hotkey_available(key: hotkey::Hotkey) -> bool {
    sys::HotkeyRegistration::register(Default::default(), 0xbfff, key.modifiers, key.key).is_some()
}

pub fn widgets_frame(config: &Config) -> Result<Option<Vec<u8>>, ShellError> {
    widgets::render_frame(config).map(|frame| frame.map(|f| f.encode()))
}

pub fn shell_icon(path: &Path, size: u32) -> Option<Vec<u8>> {
    sys::init_com();
    let icon = sys::shell_icon(path, size)?;
    let frame = widgets::Frame {
        width: icon.width,
        height: icon.height,
        weather_failed: false,
        pixels: icon.bgra,
    };
    Some(frame.encode())
}

pub fn find_place(name: &str) -> Option<weather::Place> {
    let body = sys::http_get(&weather::geocode_url(name))
        .inspect_err(|e| log::warn!("city lookup failed: {e}"))
        .ok()?;
    weather::parse_place(&body)
}

pub fn focus_window(title: &str) -> bool {
    sys::focus_window(title)
}
