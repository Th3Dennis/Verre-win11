mod dock;
mod menubar;
mod sys;
mod taskbar;

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use dock::Dock;
use menubar::MenuBar;
use sys::{Event, MenuItem};
use verre_core::config::Config;
use verre_core::ipc::{self, Message};

pub use sys::SingleInstance;

#[derive(Debug, thiserror::Error)]
pub enum ShellError {
    #[error("win32 call failed: {0}")]
    Win32(#[from] windows::core::Error),
}

const MENU_SETTINGS: u32 = 1;
const MENU_TOGGLE: u32 = 2;
const MENU_RESTORE: u32 = 3;
const MENU_QUIT: u32 = 4;

struct Shell {
    config_path: PathBuf,
    config: Config,
    bar: Option<MenuBar>,
    dock: Option<Dock>,
    taskbar: taskbar::Taskbar,
    tray: sys::Tray,
    window: sys::MessageWindow,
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
            Event::TaskbarCreated => {
                log::info!("taskbar recreated by Explorer");
                self.taskbar.reapply();
                if !self.tray.show() {
                    log::error!("failed to add tray icon after taskbar restart");
                }
                // AppBar registrations die with Explorer, so register both bars again
                self.bar = None;
                self.dock = None;
                self.apply();
            }
            Event::TaskbarShown => self.taskbar.hide_again(),
            Event::TrayOpen => open_settings(),
            Event::TrayMenu { x, y } => self.tray_menu(x, y),
            event => {
                let owner = self.window.hwnd();
                let for_dock = matches!(
                    event,
                    Event::Dock(_)
                        | Event::WindowsChanged
                        | Event::DisplayChanged
                        | Event::ThemeChanged
                );
                let for_bar = !matches!(event, Event::Dock(_) | Event::WindowsChanged);
                if for_bar {
                    let action = self.bar.as_mut().and_then(|bar| bar.handle(event, owner));
                    if action == Some(menubar::Action::OpenSettings) {
                        open_settings();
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
            }
        }
    }

    fn save_pinned(&mut self, pinned: Vec<verre_core::config::PinnedApp>) {
        self.reload();
        self.config.dock.pinned = pinned;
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
        taskbar: taskbar::Taskbar::default(),
        tray,
        window,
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

pub fn focus_window(title: &str) -> bool {
    sys::focus_window(title)
}
