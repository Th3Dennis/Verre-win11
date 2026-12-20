use windows_registry::CURRENT_USER;

use crate::config::Theme;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

pub fn system_uses_light_theme() -> bool {
    let value = CURRENT_USER
        .open(PERSONALIZE)
        .and_then(|key| key.get_u32("SystemUsesLightTheme"));
    value.ok() != Some(0)
}

pub fn is_dark(theme: Theme) -> bool {
    match theme {
        Theme::System => !system_uses_light_theme(),
        Theme::Light => false,
        Theme::Dark => true,
    }
}
