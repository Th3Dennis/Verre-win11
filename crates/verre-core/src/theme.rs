use windows_registry::CURRENT_USER;

use crate::config::Theme;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

pub fn system_uses_light_theme() -> bool {
    let value = CURRENT_USER
        .open(PERSONALIZE)
        .and_then(|key| key.get_u32("SystemUsesLightTheme"));
    value.ok() != Some(0)
}

// Flips apps and system theme together like the Windows settings page does
pub fn set_system_dark(dark: bool) -> windows_registry::Result<()> {
    let key = CURRENT_USER.create(PERSONALIZE)?;
    let light = u32::from(!dark);
    key.set_u32("AppsUseLightTheme", light)?;
    key.set_u32("SystemUsesLightTheme", light)
}

pub fn is_dark(theme: Theme) -> bool {
    match theme {
        Theme::System => !system_uses_light_theme(),
        Theme::Light => false,
        Theme::Dark => true,
    }
}
