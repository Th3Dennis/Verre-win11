use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use std::{env, fs};

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, IconData, RichText};
use verre_core::autostart::{self, Autostart};
use verre_core::config::{ClickAction, Config, PinnedApp};
use verre_core::ipc::{self, Message};
use verre_core::paths;
use verre_shell::ShellError;

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error(transparent)]
    Shell(#[from] ShellError),
    #[error("no usable system font found")]
    NoFont,
    #[error("settings window failed: {0}")]
    Ui(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    MenuBar,
    Dock,
    ControlCenter,
    Appearance,
    About,
}

impl Section {
    const ALL: [Self; 6] = [
        Self::General,
        Self::MenuBar,
        Self::Dock,
        Self::ControlCenter,
        Self::Appearance,
        Self::About,
    ];

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|s| s.label().replace(' ', "").eq_ignore_ascii_case(name))
    }

    fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::MenuBar => "Menu bar",
            Self::Dock => "Dock",
            Self::ControlCenter => "Control Centre",
            Self::Appearance => "Appearance",
            Self::About => "About",
        }
    }

    fn milestone(self) -> Option<&'static str> {
        match self {
            Self::ControlCenter => Some("M5"),
            Self::Appearance => Some("M6"),
            Self::General | Self::MenuBar | Self::Dock | Self::About => None,
        }
    }
}

struct App {
    config_path: PathBuf,
    config: Config,
    config_modified: Option<SystemTime>,
    section: Section,
    autostart: Autostart,
    notice: Option<String>,
    new_pin: String,
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn open_in_explorer(target: &str) -> std::io::Result<()> {
    Command::new("explorer.exe").arg(target).spawn().map(drop)
}

impl App {
    fn new(config_path: PathBuf, config: Config, section: Section) -> Self {
        Self {
            config_modified: modified(&config_path),
            config_path,
            config,
            section,
            autostart: Autostart::default(),
            notice: None,
            new_pin: String::new(),
        }
    }

    // Picks up changes made by the shell, for example the tray toggle
    fn refresh_config(&mut self) {
        let current = modified(&self.config_path);
        if current == self.config_modified {
            return;
        }
        self.config_modified = current;
        match Config::load_or_create(&self.config_path) {
            Ok(config) => self.config = config,
            Err(e) => self.notice = Some(format!("Could not read the config: {e}")),
        }
    }

    fn save(&mut self, message: Message) {
        match self.config.save(&self.config_path) {
            Ok(()) => {
                self.config_modified = modified(&self.config_path);
                verre_shell::send(message);
            }
            Err(e) => self.notice = Some(format!("Could not save settings: {e}")),
        }
    }

    fn report<E: std::fmt::Display>(&mut self, action: &str, result: Result<(), E>) {
        self.notice = result.err().map(|e| format!("{action} failed: {e}"));
    }

    fn general(&mut self, ui: &mut egui::Ui) {
        let running = verre_shell::is_running();
        ui.horizontal(|ui| {
            ui.label(if running {
                "Shell is running."
            } else {
                "Shell is not running."
            });
            if !running && ui.button("Start shell").clicked() {
                let result = verre_shell::start();
                self.report("Starting the shell", result);
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
        });
        ui.add_space(8.0);

        if ui
            .checkbox(&mut self.config.general.enabled, "Skin enabled")
            .changed()
        {
            let enabled = self.config.general.enabled;
            self.save(if enabled {
                Message::Enable
            } else {
                Message::Disable
            });
            if enabled && !running {
                let result = verre_shell::start();
                self.report("Starting the shell", result);
                ui.ctx().request_repaint_after(Duration::from_millis(500));
            }
        }

        let state = self.autostart.state();
        let mut on = matches!(state, Ok(autostart::State::On));
        if ui.checkbox(&mut on, "Start with Windows").changed() {
            let result = env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|exe| self.autostart.set(on, &exe).map_err(|e| e.to_string()));
            self.report("Changing autostart", result);
        }
        match state {
            Ok(autostart::State::DisabledInTaskManager) => {
                ui.label(
                    RichText::new(
                        "Autostart is disabled in Task Manager. Turning it on here enables it again.",
                    )
                    .weak(),
                );
            }
            Err(e) => {
                ui.label(RichText::new(format!("Could not read autostart state: {e}")).weak());
            }
            _ => {}
        }
        ui.add_space(12.0);

        if ui.button("Restore Windows taskbar now").clicked() {
            // A running shell would hide it again, so turn the skin off through it
            if running {
                self.config.general.enabled = false;
                self.save(Message::Disable);
            } else {
                let result = verre_shell::restore();
                self.report("Restoring the taskbar", result);
            }
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.button("Open config folder").clicked() {
                let result = paths::config_dir()
                    .map_err(|e| e.to_string())
                    .and_then(|dir| open_dir(&dir));
                self.report("Opening the config folder", result);
            }
            if ui.button("Open log folder").clicked() {
                let result = paths::log_dir()
                    .map_err(|e| e.to_string())
                    .and_then(|dir| open_dir(&dir));
                self.report("Opening the log folder", result);
            }
        });
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let bar = &mut self.config.menubar;
        let mut changed = ui.checkbox(&mut bar.enabled, "Show menu bar").changed();
        ui.add_enabled_ui(bar.enabled, |ui| {
            ui.add_space(8.0);
            let height = ui.add(egui::Slider::new(&mut bar.height, 22..=40).text("Height"));
            changed |= height.drag_stopped() || (height.changed() && !height.dragged());
            changed |= ui
                .checkbox(&mut bar.transparent, "Fully transparent background")
                .changed();
            ui.add_space(12.0);
            ui.label(RichText::new("Items").strong());
            for (value, label) in [
                (&mut bar.show_wifi, "Wi-Fi"),
                (&mut bar.show_battery, "Battery"),
                (&mut bar.show_volume, "Volume"),
                (&mut bar.show_control_center, "Control Centre"),
                (&mut bar.show_clock, "Clock"),
            ] {
                changed |= ui.checkbox(value, label).changed();
            }
            ui.add_space(12.0);
            ui.label(RichText::new("Clock").strong());
            for (value, label) in [
                (&mut bar.clock_24h, "24 hour time"),
                (&mut bar.show_weekday, "Show weekday"),
                (&mut bar.show_date, "Show date"),
            ] {
                changed |= ui.checkbox(value, label).changed();
            }
        });
        if changed {
            self.save(Message::ConfigChanged);
        }
    }

    fn dock(&mut self, ui: &mut egui::Ui) {
        let dock = &mut self.config.dock;
        let mut changed = ui.checkbox(&mut dock.enabled, "Show dock").changed();
        ui.add_enabled_ui(dock.enabled, |ui| {
            ui.add_space(8.0);
            let size = ui.add(egui::Slider::new(&mut dock.icon_size, 32..=96).text("Icon size"));
            changed |= size.drag_stopped() || (size.changed() && !size.dragged());
            changed |= ui
                .checkbox(&mut dock.magnification, "Magnify icons on hover")
                .changed();
            ui.add_enabled_ui(dock.magnification, |ui| {
                let strength = ui.add(
                    egui::Slider::new(&mut dock.magnification_strength, 1.1..=2.0)
                        .text("Magnification"),
                );
                changed |= strength.drag_stopped() || (strength.changed() && !strength.dragged());
            });
            changed |= ui
                .checkbox(&mut dock.auto_hide, "Automatically hide and show the dock")
                .changed();
            ui.add_space(12.0);
            ui.label(RichText::new("Clicking the app in front").strong());
            for (value, label) in [
                (ClickAction::Minimize, "Minimises it"),
                (ClickAction::Activate, "Switches between its windows"),
            ] {
                changed |= ui
                    .radio_value(&mut dock.foreground_click, value, label)
                    .changed();
            }
            ui.add_space(12.0);
            ui.label(RichText::new("Pinned apps").strong());
            let count = dock.pinned.len();
            let mut edit = None;
            for (i, app) in dock.pinned.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                        edit = Some((i, Some(i - 1)));
                    }
                    if ui.add_enabled(i + 1 < count, egui::Button::new("Down")).clicked() {
                        edit = Some((i, Some(i + 1)));
                    }
                    if ui.button("Remove").clicked() {
                        edit = Some((i, None));
                    }
                    ui.label(app.path.display().to_string());
                });
            }
            match edit {
                Some((i, Some(j))) => dock.pinned.swap(i, j),
                Some((i, None)) => drop(dock.pinned.remove(i)),
                None => {}
            }
            changed |= edit.is_some();
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_pin)
                        .hint_text("Path to an .exe or .lnk file")
                        .desired_width(320.0),
                );
                let path = self.new_pin.trim().trim_matches('"');
                if ui.button("Add").clicked() && !path.is_empty() {
                    dock.pinned.push(PinnedApp {
                        path: path.into(),
                        args: None,
                    });
                    self.new_pin.clear();
                    changed = true;
                }
            });
            ui.label(
                RichText::new(
                    "Files dropped on this window are pinned too. Drag icons in the dock to reorder them, or out of it to remove them.",
                )
                .weak(),
            );
        });
        let dropped: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect()
        });
        for path in dropped {
            dock.pinned.push(PinnedApp { path, args: None });
            changed = true;
        }
        if changed {
            self.save(Message::ConfigChanged);
        }
    }

    fn about(&mut self, ui: &mut egui::Ui) {
        ui.label(format!("Verre {}", env!("CARGO_PKG_VERSION")));
        ui.label("A macOS style shell skin for Windows 11.");
        ui.add_space(8.0);
        ui.label("MIT licence.");
        let url = env!("CARGO_PKG_REPOSITORY");
        if ui.link(url).clicked() {
            let result = open_in_explorer(url);
            self.report("Opening the link", result);
        }
    }
}

fn open_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    open_in_explorer(&dir.to_string_lossy()).map_err(|e| e.to_string())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.refresh_config();
        egui::Panel::left("sections")
            .resizable(false)
            .exact_size(170.0)
            .show(ui, |ui| {
                ui.add_space(12.0);
                for section in Section::ALL {
                    ui.selectable_value(&mut self.section, section, section.label());
                }
            });
        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(4.0);
            ui.heading(self.section.label());
            ui.add_space(12.0);
            match (self.section, self.section.milestone()) {
                (Section::General, _) => self.general(ui),
                (Section::MenuBar, _) => self.menu_bar(ui),
                (Section::Dock, _) => self.dock(ui),
                (Section::About, _) => self.about(ui),
                (_, Some(milestone)) => {
                    ui.label(
                        RichText::new(format!("These settings arrive with milestone {milestone}."))
                            .weak(),
                    );
                }
                _ => {}
            }
            if let Some(notice) = &self.notice {
                ui.add_space(16.0);
                ui.colored_label(ui.visuals().error_fg_color, notice);
            }
        });
    }
}

fn load_fonts() -> Option<FontDefinitions> {
    let dir = PathBuf::from(env::var_os("WINDIR")?).join("Fonts");
    let read = |names: &[&str]| names.iter().find_map(|name| fs::read(dir.join(name)).ok());
    let ui_font = read(&["SegUIVar.ttf", "segoeui.ttf"])?;
    let mut fonts = FontDefinitions::empty();
    let mut add = |name: &str, data: Vec<u8>, families: &[FontFamily]| {
        fonts
            .font_data
            .insert(name.into(), FontData::from_owned(data).into());
        for family in families {
            fonts
                .families
                .entry(family.clone())
                .or_default()
                .push(name.into());
        }
    };
    let mono = read(&["consola.ttf"]);
    if let Some(mono) = mono {
        add("mono", mono, &[FontFamily::Monospace]);
    }
    add(
        "ui",
        ui_font,
        &[FontFamily::Proportional, FontFamily::Monospace],
    );
    if let Some(symbols) = read(&["seguisym.ttf"]) {
        add(
            "symbols",
            symbols,
            &[FontFamily::Proportional, FontFamily::Monospace],
        );
    }
    Some(fonts)
}

pub fn run(
    config_path: PathBuf,
    config: Config,
    section: Option<&str>,
) -> Result<(), SettingsError> {
    let section = section
        .and_then(Section::from_name)
        .unwrap_or(Section::General);
    let Some(_instance) =
        verre_shell::SingleInstance::acquire(ipc::SETTINGS_MUTEX).map_err(ShellError::from)?
    else {
        verre_shell::focus_window(ipc::SETTINGS_TITLE);
        return Ok(());
    };
    let fonts = load_fonts().ok_or(SettingsError::NoFont)?;
    let icon_size = 64;
    let icon = IconData {
        rgba: verre_render::icon::logo_rgba(icon_size),
        width: icon_size,
        height: icon_size,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(ipc::SETTINGS_TITLE)
            .with_inner_size([720.0, 480.0])
            .with_min_inner_size([560.0, 380.0])
            .with_icon(icon),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        ipc::SETTINGS_TITLE,
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(fonts);
            Ok(Box::new(App::new(config_path, config, section)))
        }),
    )
    .map_err(|e| SettingsError::Ui(e.to_string()))
}
