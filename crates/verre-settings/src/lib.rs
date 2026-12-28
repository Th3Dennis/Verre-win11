use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};
use std::{env, fs};

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, IconData, RichText};
use verre_core::autostart::{self, Autostart};
use verre_core::config::{ClickAction, Config, DockDisplay, PinnedApp, Theme as ThemeChoice};
use verre_core::hotkey;
use verre_core::ipc::{self, Message};
use verre_core::paths;
use verre_shell::ShellError;

use style::Theme;

mod style;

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
    Widgets,
    Appearance,
    About,
}

impl Section {
    const ALL: [Self; 7] = [
        Self::General,
        Self::MenuBar,
        Self::Dock,
        Self::ControlCenter,
        Self::Widgets,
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
            Self::Widgets => "Widgets",
            Self::Appearance => "Appearance",
            Self::About => "About",
        }
    }

    fn color(self) -> egui::Color32 {
        let rgb = |r, g, b| egui::Color32::from_rgb(r, g, b);
        match self {
            Self::General => rgb(0x8e, 0x8e, 0x93),
            Self::MenuBar => rgb(0x0a, 0x84, 0xff),
            Self::Dock => rgb(0x5e, 0x5c, 0xe6),
            Self::ControlCenter => rgb(0x63, 0x63, 0x66),
            Self::Widgets => rgb(0xff, 0x9f, 0x0a),
            Self::Appearance => rgb(0x1c, 0x1c, 0x1e),
            Self::About => rgb(0x34, 0xc7, 0x59),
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
    hotkey: String,
    city: String,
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
            hotkey: config.hotkeys.control_center.clone(),
            city: config.widgets.city.clone(),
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

    fn general(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let running = verre_shell::is_running();
        let mut enabled_changed = false;
        let mut autostart = None;
        let state = self.autostart.state();
        theme.card(ui, |ui| {
            theme.row(ui, "Shell", |ui| {
                if !running && ui.button("Start").clicked() {
                    let result = verre_shell::start();
                    self.report("Starting the shell", result);
                    ui.ctx().request_repaint_after(Duration::from_millis(500));
                }
                ui.label(
                    RichText::new(if running { "Running" } else { "Not running" })
                        .color(theme.weak),
                );
            });
            theme.divider(ui);
            enabled_changed =
                theme.toggle_row(ui, "Skin enabled", &mut self.config.general.enabled);
            theme.divider(ui);
            let mut on = matches!(state, Ok(autostart::State::On));
            if theme.toggle_row(ui, "Start with Windows", &mut on) {
                autostart = Some(on);
            }
        });
        match &state {
            Ok(autostart::State::DisabledInTaskManager) => theme.note(
                ui,
                "Autostart is disabled in Task Manager. Turning it on here enables it again.",
            ),
            Err(e) => theme.note(ui, &format!("Could not read autostart state: {e}")),
            _ => {}
        }
        if enabled_changed {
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
        if let Some(on) = autostart {
            let result = env::current_exe()
                .map_err(|e| e.to_string())
                .and_then(|exe| self.autostart.set(on, &exe).map_err(|e| e.to_string()));
            self.report("Changing autostart", result);
        }

        theme.group_label(ui, "Maintenance");
        let mut restore = false;
        let mut open = None;
        theme.card(ui, |ui| {
            theme.row(ui, "Windows taskbar", |ui| {
                restore = ui.button("Restore now").clicked();
            });
            theme.divider(ui);
            theme.row(ui, "Files", |ui| {
                if ui.button("Log folder").clicked() {
                    open = Some(false);
                }
                if ui.button("Config folder").clicked() {
                    open = Some(true);
                }
            });
        });
        if restore {
            // A running shell would hide it again, so turn the skin off through it
            if running {
                self.config.general.enabled = false;
                self.save(Message::Disable);
            } else {
                let result = verre_shell::restore();
                self.report("Restoring the taskbar", result);
            }
        }
        if let Some(config) = open {
            let dir = if config {
                paths::config_dir()
            } else {
                paths::log_dir()
            };
            let result = dir
                .map_err(|e| e.to_string())
                .and_then(|dir| open_dir(&dir));
            self.report("Opening the folder", result);
        }
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let bar = &mut self.config.menubar;
        let mut changed = false;
        theme.card(ui, |ui| {
            changed |= theme.toggle_row(ui, "Show menu bar", &mut bar.enabled);
            ui.add_enabled_ui(bar.enabled, |ui| {
                theme.divider(ui);
                theme.row(ui, "Height", |ui| {
                    let height = ui.add(egui::Slider::new(&mut bar.height, 22..=40));
                    changed |= slider_done(&height);
                });
                theme.divider(ui);
                changed |= theme.toggle_row(ui, "Transparent background", &mut bar.transparent);
                theme.divider(ui);
                changed |= theme.toggle_row(ui, "Show on all displays", &mut bar.all_displays);
                theme.divider(ui);
                changed |= theme.toggle_row(
                    ui,
                    "Hide automatically, show when the mouse is at the top",
                    &mut bar.auto_hide,
                );
            });
        });
        ui.add_enabled_ui(bar.enabled, |ui| {
            theme.group_label(ui, "Items");
            theme.card(ui, |ui| {
                let items = [
                    (&mut bar.show_wifi, "Wi-Fi"),
                    (&mut bar.show_battery, "Battery"),
                    (
                        &mut bar.show_mouse_battery,
                        "Mouse battery (Razer DeathAdder V4 Pro)",
                    ),
                    (&mut bar.show_volume, "Volume"),
                    (&mut bar.show_control_center, "Control Centre"),
                    (&mut bar.show_tray, "Background apps (arrow)"),
                    (&mut bar.show_clock, "Clock"),
                ];
                let last = items.len() - 1;
                for (i, (value, label)) in items.into_iter().enumerate() {
                    changed |= theme.toggle_row(ui, label, value);
                    if i < last {
                        theme.divider(ui);
                    }
                }
            });
            theme.card(ui, |ui| {
                changed |= theme.toggle_row(
                    ui,
                    "Wi-Fi, sound and battery open their own panel",
                    &mut bar.status_menus,
                );
            });
            theme.group_label(ui, "Clock");
            theme.card(ui, |ui| {
                changed |= theme.toggle_row(ui, "24 hour time", &mut bar.clock_24h);
                theme.divider(ui);
                changed |= theme.toggle_row(ui, "Show weekday", &mut bar.show_weekday);
                theme.divider(ui);
                changed |= theme.toggle_row(ui, "Show date", &mut bar.show_date);
            });
        });
        if changed {
            self.save(Message::ConfigChanged);
        }
    }

    fn dock(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let dock = &mut self.config.dock;
        let mut changed = false;
        theme.card(ui, |ui| {
            changed |= theme.toggle_row(ui, "Show dock", &mut dock.enabled);
            ui.add_enabled_ui(dock.enabled, |ui| {
                theme.divider(ui);
                theme.row(ui, "Size", |ui| {
                    let size = ui.add(egui::Slider::new(&mut dock.icon_size, 32..=96));
                    changed |= slider_done(&size);
                });
                theme.divider(ui);
                changed |= theme.toggle_row(ui, "Magnification", &mut dock.magnification);
                ui.add_enabled_ui(dock.magnification, |ui| {
                    theme.divider(ui);
                    theme.row(ui, "Magnification strength", |ui| {
                        let strength = ui.add(egui::Slider::new(
                            &mut dock.magnification_strength,
                            1.1..=2.0,
                        ));
                        changed |= slider_done(&strength);
                    });
                });
                theme.divider(ui);
                changed |= theme.toggle_row(
                    ui,
                    "Automatically hide and show the dock",
                    &mut dock.auto_hide,
                );
                ui.add_enabled_ui(dock.auto_hide, |ui| {
                    theme.divider(ui);
                    changed |= theme.toggle_row(
                        ui,
                        "Show the dock with the Start menu",
                        &mut dock.show_with_start,
                    );
                });
                theme.divider(ui);
                theme.row(ui, "Display", |ui| {
                    egui::ComboBox::from_id_salt("dock_display")
                        .selected_text(display_label(dock.display))
                        .show_ui(ui, |ui| {
                            for value in [DockDisplay::Primary, DockDisplay::Active] {
                                changed |= ui
                                    .selectable_value(
                                        &mut dock.display,
                                        value,
                                        display_label(value),
                                    )
                                    .changed();
                            }
                        });
                });
                theme.divider(ui);
                theme.row(ui, "Clicking the app in front", |ui| {
                    egui::ComboBox::from_id_salt("foreground_click")
                        .selected_text(click_label(dock.foreground_click))
                        .show_ui(ui, |ui| {
                            for value in [ClickAction::Minimize, ClickAction::Activate] {
                                changed |= ui
                                    .selectable_value(
                                        &mut dock.foreground_click,
                                        value,
                                        click_label(value),
                                    )
                                    .changed();
                            }
                        });
                });
            });
        });

        theme.group_label(ui, "Pinned apps");
        theme.card(ui, |ui| {
            changed |= theme.toggle_row(
                ui,
                "Same apps as the Windows taskbar",
                &mut dock.taskbar_pins,
            );
        });
        if dock.taskbar_pins {
            theme.note(
                ui,
                "Pin and unpin apps in the Windows taskbar. Changing the dock by hand turns this off.",
            );
        }
        let count = dock.pinned.len();
        let mut edit = None;
        let manual = !dock.taskbar_pins;
        ui.add_enabled_ui(manual, |ui| {
            theme.card(ui, |ui| {
                for (i, app) in dock.pinned.iter().enumerate() {
                    let name = app.path.file_name().map_or_else(
                        || app.path.display().to_string(),
                        |n| n.to_string_lossy().into(),
                    );
                    theme.row(ui, &name, |ui| {
                        if ui.button("Remove").clicked() {
                            edit = Some((i, None));
                        }
                        if ui
                            .add_enabled(i + 1 < count, egui::Button::new("Down"))
                            .clicked()
                        {
                            edit = Some((i, Some(i + 1)));
                        }
                        if ui.add_enabled(i > 0, egui::Button::new("Up")).clicked() {
                            edit = Some((i, Some(i - 1)));
                        }
                    });
                    theme.divider(ui);
                }
                ui.horizontal(|ui| {
                    ui.set_min_height(30.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_pin)
                            .hint_text("Path to an .exe or .lnk file")
                            .desired_width(ui.available_width() - 60.0),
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
            })
        });
        match edit {
            Some((i, Some(j))) => dock.pinned.swap(i, j),
            Some((i, None)) => drop(dock.pinned.remove(i)),
            None => {}
        }
        changed |= edit.is_some();
        theme.note(
            ui,
            "Files dropped on this window are pinned too. Drag icons in the dock to reorder them, or out of it to remove them.",
        );
        let dropped: Vec<PathBuf> = ui.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect()
        });
        for path in dropped {
            dock.pinned.push(PinnedApp { path, args: None });
            dock.taskbar_pins = false;
            changed = true;
        }
        if changed {
            self.save(Message::ConfigChanged);
        }
    }

    fn control_center(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let mut changed = false;
        let center = &mut self.config.control_center;
        theme.card(ui, |ui| {
            changed |= theme.toggle_row(ui, "Show Control Centre", &mut center.enabled);
        });
        let enabled = center.enabled;
        let mut shortcut_done = false;
        ui.add_enabled_ui(enabled, |ui| {
            theme.group_label(ui, "Shortcut");
            theme.card(ui, |ui| {
                theme.row(ui, "Open and close", |ui| {
                    let field =
                        ui.add(egui::TextEdit::singleline(&mut self.hotkey).desired_width(140.0));
                    shortcut_done = field.lost_focus();
                });
            });
            theme.note(
                ui,
                "Modifiers Win, Ctrl, Alt, Shift plus a key, for example Win+Alt+C.",
            );
            theme.group_label(ui, "Tiles");
            theme.card(ui, |ui| {
                let tiles = [
                    (&mut center.wifi, "Wi-Fi"),
                    (&mut center.bluetooth, "Bluetooth"),
                    (&mut center.focus, "Focus"),
                    (&mut center.dark_mode, "Dark Mode"),
                    (&mut center.brightness, "Display brightness"),
                    (&mut center.volume, "Sound"),
                    (&mut center.output_device, "Show output device"),
                    (&mut center.now_playing, "Now Playing"),
                    (&mut center.battery, "Battery"),
                ];
                let last = tiles.len() - 1;
                for (i, (value, label)) in tiles.into_iter().enumerate() {
                    changed |= theme.toggle_row(ui, label, value);
                    if i < last {
                        theme.divider(ui);
                    }
                }
            });
        });
        if shortcut_done {
            changed |= self.apply_hotkey();
        }
        if changed {
            self.save(Message::ConfigChanged);
        }
    }

    fn apply_hotkey(&mut self) -> bool {
        let text = self.hotkey.trim().to_owned();
        if text == self.config.hotkeys.control_center {
            return false;
        }
        match hotkey::parse(&text) {
            Err(e) => self.notice = Some(format!("Shortcut not saved: {e}")),
            Ok(key) if !verre_shell::hotkey_available(key) => {
                self.notice = Some(format!("{text} is already used by another app."))
            }
            Ok(_) => {
                self.notice = None;
                self.config.hotkeys.control_center = text;
                return true;
            }
        }
        false
    }

    fn appearance(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let mut changed = false;
        let appearance = &mut self.config.appearance;
        theme.card(ui, |ui| {
            theme.row(ui, "Appearance", |ui| {
                for (value, label) in [
                    (ThemeChoice::Dark, "Dark"),
                    (ThemeChoice::Light, "Light"),
                    (ThemeChoice::System, "Auto"),
                ] {
                    changed |= ui
                        .selectable_value(&mut appearance.theme, value, label)
                        .changed();
                }
            });
            theme.divider(ui);
            theme.row(ui, "Accent colour", |ui| {
                for (name, rgb) in verre_core::theme::ACCENTS.iter().rev() {
                    let hex = verre_core::theme::to_hex(*rgb);
                    let selected = appearance.accent.as_deref() == Some(hex.as_str());
                    if theme
                        .swatch(ui, Some(*rgb), selected)
                        .on_hover_text(*name)
                        .clicked()
                    {
                        appearance.accent = Some(hex);
                        changed = true;
                    }
                }
                let windows = appearance.accent.is_none();
                if theme
                    .swatch(ui, None, windows)
                    .on_hover_text("Follow Windows")
                    .clicked()
                {
                    appearance.accent = None;
                    changed = true;
                }
            });
        });
        theme.group_label(ui, "Glass");
        theme.card(ui, |ui| {
            theme.row(ui, "Tint", |ui| {
                let tint = ui.add(egui::Slider::new(&mut appearance.tint_opacity, 0.0..=1.0));
                changed |= slider_done(&tint);
            });
            theme.divider(ui);
            theme.row(ui, "Corner radius", |ui| {
                let radius = ui.add(egui::Slider::new(&mut appearance.corner_radius, 0..=24));
                changed |= slider_done(&radius);
            });
            theme.divider(ui);
            theme.row(ui, "Text size", |ui| {
                let size = ui.add(
                    egui::Slider::new(&mut appearance.font_scale, 0.8..=1.5).fixed_decimals(2),
                );
                changed |= slider_done(&size);
            });
        });
        theme.group_label(ui, "Motion");
        theme.card(ui, |ui| {
            changed |= theme.toggle_row(ui, "Reduce motion", &mut appearance.reduce_motion);
        });
        theme.note(
            ui,
            "Animations also stop when Animation effects is off in the Windows accessibility settings.",
        );
        if changed {
            self.save(Message::ConfigChanged);
        }
    }

    fn widgets(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let mut changed = false;
        let mut find = false;
        let widgets = &mut self.config.widgets;
        theme.card(ui, |ui| {
            changed |= theme.toggle_row(ui, "Show widgets on the desktop", &mut widgets.enabled);
        });
        ui.add_enabled_ui(widgets.enabled, |ui| {
            theme.group_label(ui, "Widgets");
            theme.card(ui, |ui| {
                changed |= theme.toggle_row(ui, "Calendar", &mut widgets.calendar);
                theme.divider(ui);
                changed |= theme.toggle_row(ui, "Weather", &mut widgets.weather);
                theme.divider(ui);
                theme.row(ui, "Size", |ui| {
                    let size = ui.add(egui::Slider::new(
                        &mut widgets.scale,
                        verre_shell::WIDGET_ZOOM,
                    ));
                    changed |= slider_done(&size);
                });
                theme.divider(ui);
                changed |= theme.toggle_row(ui, "Lock widgets", &mut widgets.locked);
                theme.divider(ui);
                theme.row(ui, "Positions", |ui| {
                    let moved =
                        widgets.calendar_position.is_some() || widgets.weather_position.is_some();
                    if ui.add_enabled(moved, egui::Button::new("Reset")).clicked() {
                        widgets.calendar_position = None;
                        widgets.weather_position = None;
                        changed = true;
                    }
                });
            });
            theme.note(
                ui,
                "Drag each widget to move it, and hold Ctrl and turn the mouse wheel over one to change the size. Right click a widget to lock them. Locked widgets ignore the mouse until you unlock them here.",
            );
            theme.group_label(ui, "Weather");
            theme.card(ui, |ui| {
                theme.row(ui, "City", |ui| {
                    find = ui.button("Find").clicked();
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.city)
                            .hint_text("Zurich")
                            .desired_width(160.0),
                    );
                    find |= field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                });
                theme.divider(ui);
                changed |= theme.toggle_row(ui, "Fahrenheit", &mut widgets.fahrenheit);
            });
            if !widgets.city.is_empty() {
                theme.note(
                    ui,
                    &format!(
                        "{} at {:.2}, {:.2}",
                        widgets.city, widgets.latitude, widgets.longitude
                    ),
                );
            }
            theme.note(
                ui,
                "Forecasts come from Open-Meteo. Only the coordinates of the city are sent.",
            );
        });
        if find {
            changed |= self.find_city();
        }
        if changed {
            self.save(Message::ConfigChanged);
        }
    }

    fn find_city(&mut self) -> bool {
        let query = self.city.trim().to_owned();
        if query.is_empty() {
            return false;
        }
        match verre_shell::find_place(&query) {
            Some(place) => {
                self.notice = None;
                self.city = place.name.clone();
                let widgets = &mut self.config.widgets;
                widgets.city = place.name;
                widgets.latitude = place.latitude;
                widgets.longitude = place.longitude;
                true
            }
            None => {
                self.notice = Some(format!("No place found for \"{query}\"."));
                false
            }
        }
    }

    fn about(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        let url = env!("CARGO_PKG_REPOSITORY");
        let mut open = false;
        theme.card(ui, |ui| {
            theme.row(ui, "Version", |ui| {
                ui.label(RichText::new(env!("CARGO_PKG_VERSION")).color(theme.weak));
            });
            theme.divider(ui);
            theme.row(ui, "Licence", |ui| {
                ui.label(RichText::new("MIT").color(theme.weak));
            });
            theme.divider(ui);
            theme.row(ui, "Source", |ui| open = ui.link(url).clicked());
        });
        theme.note(ui, "A macOS style shell skin for Windows 11.");
        if open {
            let result = open_in_explorer(url);
            self.report("Opening the link", result);
        }
    }
}

fn slider_done(response: &egui::Response) -> bool {
    response.drag_stopped() || (response.changed() && !response.dragged())
}

fn click_label(action: ClickAction) -> &'static str {
    match action {
        ClickAction::Minimize => "Minimises it",
        ClickAction::Activate => "Switches windows",
    }
}

fn display_label(display: DockDisplay) -> &'static str {
    match display {
        DockDisplay::Primary => "Main display",
        DockDisplay::Active => "Follows the app in front",
    }
}

fn open_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    open_in_explorer(&dir.to_string_lossy()).map_err(|e| e.to_string())
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.refresh_config();
        let appearance = &self.config.appearance;
        let theme = Theme::new(
            verre_core::theme::is_dark(appearance.theme),
            verre_core::theme::accent(appearance),
        );
        theme.apply(ui.ctx());
        egui::Panel::left("sections")
            .resizable(false)
            .exact_size(200.0)
            .frame(
                egui::Frame::new()
                    .fill(theme.sidebar)
                    .inner_margin(egui::Margin::symmetric(10, 14)),
            )
            .show(ui, |ui| {
                for section in Section::ALL {
                    if theme.sidebar_item(
                        ui,
                        section.label(),
                        section.color(),
                        self.section == section,
                    ) {
                        self.section = section;
                    }
                }
            });
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme.window)
                    .inner_margin(egui::Margin::symmetric(24, 18)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    theme.title(ui, self.section.label());
                    match self.section {
                        Section::General => self.general(ui, &theme),
                        Section::MenuBar => self.menu_bar(ui, &theme),
                        Section::Dock => self.dock(ui, &theme),
                        Section::ControlCenter => self.control_center(ui, &theme),
                        Section::Widgets => self.widgets(ui, &theme),
                        Section::Appearance => self.appearance(ui, &theme),
                        Section::About => self.about(ui, &theme),
                    }
                    if let Some(notice) = &self.notice {
                        ui.add_space(16.0);
                        ui.colored_label(ui.visuals().error_fg_color, notice);
                    }
                });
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
            .with_inner_size([760.0, 540.0])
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
