use windows_registry::CURRENT_USER;

use crate::config::{Appearance, Theme};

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

pub const DEFAULT_ACCENT: [u8; 3] = [0x00, 0x7a, 0xff];

// macOS style choices offered in settings, None follows Windows
pub const ACCENTS: [(&str, [u8; 3]); 8] = [
    ("Blue", [0x00, 0x7a, 0xff]),
    ("Purple", [0xa5, 0x50, 0xa7]),
    ("Pink", [0xf7, 0x4f, 0x9e]),
    ("Red", [0xff, 0x52, 0x57]),
    ("Orange", [0xf7, 0x82, 0x1b]),
    ("Yellow", [0xff, 0xc6, 0x00]),
    ("Green", [0x62, 0xba, 0x46]),
    ("Graphite", [0x8c, 0x8c, 0x8c]),
];

pub fn parse_hex(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

pub fn to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

// DWM keeps the accent as 0xAABBGGRR
pub fn windows_accent() -> Option<[u8; 3]> {
    let value = CURRENT_USER
        .open(r"Software\Microsoft\Windows\DWM")
        .and_then(|key| key.get_u32("AccentColor"))
        .ok()?;
    Some([value as u8, (value >> 8) as u8, (value >> 16) as u8])
}

pub fn accent(appearance: &Appearance) -> [u8; 3] {
    appearance
        .accent
        .as_deref()
        .and_then(parse_hex)
        .or_else(windows_accent)
        .unwrap_or(DEFAULT_ACCENT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_colours() {
        assert_eq!(parse_hex("#007aff"), Some([0x00, 0x7a, 0xff]));
        assert_eq!(parse_hex(" #FF5257 "), Some([0xff, 0x52, 0x57]));
        assert_eq!(parse_hex("007aff"), None);
        assert_eq!(parse_hex("#07f"), None);
        assert_eq!(parse_hex("#zz0000"), None);
        assert_eq!(to_hex([0, 122, 255]), "#007aff");
    }

    #[test]
    fn custom_accent_wins() {
        let appearance = Appearance {
            accent: Some("#ff5257".into()),
            ..Appearance::default()
        };
        assert_eq!(accent(&appearance), [0xff, 0x52, 0x57]);
    }
}
