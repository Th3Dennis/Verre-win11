// Modifier bits match the Win32 MOD_* values
pub const ALT: u32 = 0x1;
pub const CONTROL: u32 = 0x2;
pub const SHIFT: u32 = 0x4;
pub const WIN: u32 = 0x8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: u32,
    pub key: u32,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum HotkeyError {
    #[error("unknown key \"{0}\"")]
    UnknownKey(String),
    #[error("a hotkey needs at least one modifier and exactly one key")]
    Shape,
}

fn key_code(name: &str) -> Option<u32> {
    let upper = name.to_ascii_uppercase();
    let mut chars = upper.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphanumeric() => return Some(c as u32),
        _ => {}
    }
    if let Some(n) = upper.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x70 + n - 1);
    }
    match upper.as_str() {
        "SPACE" => Some(0x20),
        "ENTER" => Some(0x0d),
        "TAB" => Some(0x09),
        _ => None,
    }
}

pub fn parse(text: &str) -> Result<Hotkey, HotkeyError> {
    let mut modifiers = 0;
    let mut key = None;
    for part in text.split('+').map(str::trim) {
        let bit = match part.to_ascii_lowercase().as_str() {
            "win" => WIN,
            "alt" => ALT,
            "ctrl" | "control" => CONTROL,
            "shift" => SHIFT,
            _ => {
                if key.is_some() {
                    return Err(HotkeyError::Shape);
                }
                key = Some(key_code(part).ok_or_else(|| HotkeyError::UnknownKey(part.into()))?);
                continue;
            }
        };
        modifiers |= bit;
    }
    match key {
        Some(key) if modifiers != 0 => Ok(Hotkey { modifiers, key }),
        _ => Err(HotkeyError::Shape),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_hotkey() {
        assert_eq!(
            parse("Win+Alt+C"),
            Ok(Hotkey {
                modifiers: WIN | ALT,
                key: 'C' as u32
            })
        );
        assert_eq!(parse(" ctrl + shift + f5 ").unwrap().key, 0x74);
        assert_eq!(parse("Alt+Space").unwrap().key, 0x20);
    }

    #[test]
    fn rejects_bad_hotkeys() {
        assert_eq!(parse("C"), Err(HotkeyError::Shape));
        assert_eq!(parse("Win+Alt"), Err(HotkeyError::Shape));
        assert_eq!(parse("Win+C+D"), Err(HotkeyError::Shape));
        assert_eq!(parse("Win+Foo"), Err(HotkeyError::UnknownKey("Foo".into())));
        assert_eq!(parse("Win+F25"), Err(HotkeyError::UnknownKey("F25".into())));
    }
}
