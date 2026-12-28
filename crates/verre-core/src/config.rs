use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use log::LevelFilter;
use serde::{Deserialize, Serialize};

pub const CURRENT_VERSION: u32 = 2;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config io error at {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("failed to serialize config: {0}")]
    Serialize(#[from] toml::ser::Error),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub version: u32,
    pub general: General,
    pub menubar: MenuBar,
    pub dock: Dock,
    pub control_center: ControlCenter,
    pub widgets: Widgets,
    pub appearance: Appearance,
    pub hotkeys: Hotkeys,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            general: General::default(),
            menubar: MenuBar::default(),
            dock: Dock::default(),
            control_center: ControlCenter::default(),
            widgets: Widgets::default(),
            appearance: Appearance::default(),
            hotkeys: Hotkeys::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    pub enabled: bool,
    pub log_level: LevelFilter,
}

impl Default for General {
    fn default() -> Self {
        Self {
            enabled: true,
            log_level: LevelFilter::Error,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MenuBar {
    pub enabled: bool,
    pub all_displays: bool,
    pub auto_hide: bool,
    pub height: u32,
    pub transparent: bool,
    pub show_wifi: bool,
    pub show_battery: bool,
    pub show_mouse_battery: bool,
    pub show_volume: bool,
    pub show_control_center: bool,
    pub show_tray: bool,
    pub status_menus: bool,
    pub show_clock: bool,
    pub clock_24h: bool,
    pub show_weekday: bool,
    pub show_date: bool,
    pub tray_order: Vec<String>,
}

impl Default for MenuBar {
    fn default() -> Self {
        Self {
            enabled: true,
            all_displays: true,
            auto_hide: false,
            height: 28,
            transparent: true,
            show_wifi: true,
            show_battery: true,
            show_mouse_battery: true,
            show_volume: true,
            show_control_center: true,
            show_tray: true,
            status_menus: true,
            show_clock: true,
            clock_24h: true,
            show_weekday: true,
            show_date: true,
            tray_order: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClickAction {
    Activate,
    Minimize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockDisplay {
    Primary,
    Active,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PinnedApp {
    pub path: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub args: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    pub enabled: bool,
    pub icon_size: u32,
    pub magnification: bool,
    pub magnification_strength: f32,
    pub auto_hide: bool,
    pub show_with_start: bool,
    pub display: DockDisplay,
    pub taskbar_pins: bool,
    pub foreground_click: ClickAction,
    pub pinned: Vec<PinnedApp>,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            enabled: true,
            icon_size: 48,
            magnification: true,
            magnification_strength: 1.5,
            auto_hide: true,
            show_with_start: true,
            display: DockDisplay::Primary,
            taskbar_pins: true,
            foreground_click: ClickAction::Minimize,
            pinned: [
                r"%WINDIR%\explorer.exe",
                r"%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe",
            ]
            .into_iter()
            .map(|path| PinnedApp {
                path: path.into(),
                args: None,
            })
            .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ControlCenter {
    pub enabled: bool,
    pub wifi: bool,
    pub bluetooth: bool,
    pub focus: bool,
    pub dark_mode: bool,
    pub volume: bool,
    pub output_device: bool,
    pub brightness: bool,
    pub now_playing: bool,
    pub battery: bool,
}

impl Default for ControlCenter {
    fn default() -> Self {
        Self {
            enabled: true,
            wifi: true,
            bluetooth: true,
            focus: true,
            dark_mode: true,
            volume: true,
            output_device: false,
            brightness: true,
            now_playing: true,
            battery: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widgets {
    pub enabled: bool,
    pub calendar: bool,
    pub weather: bool,
    pub city: String,
    pub latitude: f64,
    pub longitude: f64,
    pub fahrenheit: bool,
    pub scale: f32,
    pub locked: bool,
    #[serde(alias = "position", skip_serializing_if = "Option::is_none")]
    pub calendar_position: Option<[i32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather_position: Option<[i32; 2]>,
}

impl Default for Widgets {
    fn default() -> Self {
        Self {
            enabled: true,
            calendar: true,
            weather: true,
            city: String::new(),
            latitude: 0.0,
            longitude: 0.0,
            fahrenheit: false,
            scale: 1.0,
            locked: false,
            calendar_position: None,
            weather_position: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub theme: Theme,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    pub tint_opacity: f32,
    pub corner_radius: u32,
    pub font_scale: f32,
    pub reduce_motion: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: Theme::System,
            accent: None,
            tint_opacity: 0.6,
            corner_radius: 10,
            font_scale: 1.0,
            reduce_motion: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub control_center: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            control_center: "Win+Alt+C".into(),
        }
    }
}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> ConfigError + '_ {
    move |source| ConfigError::Io {
        path: path.to_owned(),
        source,
    }
}

impl Config {
    // Missing file is created with defaults, broken file is moved to config.toml.bak
    pub fn load_or_create(path: &Path) -> Result<Self, ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let config = Self::default();
                config.save(path)?;
                return Ok(config);
            }
            Err(e) => return Err(io_err(path)(e)),
        };
        match toml::from_str::<Self>(&text) {
            Ok(mut config) => {
                if config.migrate() {
                    config.save(path)?;
                }
                Ok(config)
            }
            Err(e) => {
                log::error!("broken config at {}: {e}", path.display());
                let backup = path.with_extension("toml.bak");
                fs::rename(path, &backup).map_err(io_err(path))?;
                let config = Self::default();
                config.save(path)?;
                Ok(config)
            }
        }
    }

    // Version 2 switched to the macOS look: see-through menu bar and a dock that hides itself
    fn migrate(&mut self) -> bool {
        if self.version >= CURRENT_VERSION {
            return false;
        }
        if self.version < 2 {
            self.menubar.transparent = true;
            self.dock.auto_hide = true;
        }
        self.version = CURRENT_VERSION;
        true
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(io_err(dir))?;
        }
        let text = toml::to_string_pretty(self)?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(io_err(&tmp))?;
        fs::rename(&tmp, path).map_err(io_err(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("verre-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn missing_file_is_created_with_defaults() {
        let path = temp_dir("missing").join("config.toml");
        let config = Config::load_or_create(&path).unwrap();
        assert_eq!(config, Config::default());
        assert!(path.exists());
    }

    #[test]
    fn roundtrip_keeps_values() {
        let path = temp_dir("roundtrip").join("config.toml");
        let mut config = Config::default();
        config.dock.pinned.push(PinnedApp {
            path: "C:\\Windows\\notepad.exe".into(),
            args: Some("--x".into()),
        });
        config.menubar.tray_order = vec![r"c:\app.exe|1".into()];
        config.appearance.theme = Theme::Dark;
        config.general.log_level = LevelFilter::Debug;
        config.save(&path).unwrap();
        assert_eq!(Config::load_or_create(&path).unwrap(), config);
    }

    #[test]
    fn partial_file_falls_back_to_defaults() {
        let dir = temp_dir("partial");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "[menubar]\nheight = 32\n").unwrap();
        let config = Config::load_or_create(&path).unwrap();
        assert_eq!(config.menubar.height, 32);
        assert_eq!(config.dock, Dock::default());
        assert_eq!(config.version, CURRENT_VERSION);
    }

    #[test]
    fn version_one_moves_to_macos_defaults() {
        let dir = temp_dir("migrate");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let text = "version = 1\n[menubar]\ntransparent = false\n[dock]\nauto_hide = false\n";
        fs::write(&path, text).unwrap();
        let config = Config::load_or_create(&path).unwrap();
        assert!(config.menubar.transparent);
        assert!(config.dock.auto_hide);
        assert_eq!(config.version, CURRENT_VERSION);
        assert!(fs::read_to_string(&path).unwrap().contains("version = 2"));
    }

    #[test]
    fn current_version_keeps_user_choices() {
        let dir = temp_dir("keep");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "version = 2\n[dock]\nauto_hide = false\n").unwrap();
        assert!(!Config::load_or_create(&path).unwrap().dock.auto_hide);
    }

    #[test]
    fn multi_display_options() {
        let config: Config =
            toml::from_str("[menubar]\nall_displays = false\n[dock]\ndisplay = \"active\"\n")
                .unwrap();
        assert!(!config.menubar.all_displays);
        assert_eq!(config.dock.display, DockDisplay::Active);
        assert!(Config::default().menubar.all_displays);
        assert_eq!(Config::default().dock.display, DockDisplay::Primary);
    }

    #[test]
    fn old_widget_position_moves_the_calendar() {
        let config: Config = toml::from_str("[widgets]\nposition = [40, 80]\n").unwrap();
        assert_eq!(config.widgets.calendar_position, Some([40, 80]));
        assert_eq!(config.widgets.weather_position, None);
        assert!(!config.widgets.locked);
    }

    #[test]
    fn broken_file_is_backed_up() {
        let dir = temp_dir("broken");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "this is = = not toml").unwrap();
        let config = Config::load_or_create(&path).unwrap();
        assert_eq!(config, Config::default());
        assert!(dir.join("config.toml.bak").exists());
        assert_eq!(Config::load_or_create(&path).unwrap(), Config::default());
    }
}
