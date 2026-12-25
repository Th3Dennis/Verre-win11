// Reads .lnk files (MS-SHLLINK) without ShellLink, which maps the shell namespace DLLs into the shell for good

const HEADER_SIZE: usize = 0x4c;
const HAS_ID_LIST: u32 = 0x1;
const HAS_LINK_INFO: u32 = 0x2;
const HAS_ICON_LOCATION: u32 = 0x40;
const IS_UNICODE: u32 = 0x80;
const HAS_EXP_STRING: u32 = 0x200;
const ICON_INDEX: usize = 0x38;
const STRING_FLAGS: [u32; 5] = [0x4, 0x8, 0x10, 0x20, HAS_ICON_LOCATION];
const ENVIRONMENT_BLOCK: u32 = 0xa000_0001;
const ICON_ENVIRONMENT_BLOCK: u32 = 0xa000_0007;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Shortcut {
    pub target: Option<String>,
    pub icon: Option<String>,
    pub icon_index: i32,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn ansi_z(bytes: &[u8], at: usize) -> Option<String> {
    let rest = bytes.get(at..)?;
    let text = &rest[..rest.iter().position(|b| *b == 0)?];
    // The code page is unknown, so anything beyond ASCII is left to the shell
    text.is_ascii()
        .then(|| String::from_utf8_lossy(text).into_owned())
}

fn units(bytes: &[u8]) -> impl Iterator<Item = u16> + '_ {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
}

fn wide_z(bytes: &[u8], at: usize) -> Option<String> {
    let units: Vec<u16> = units(bytes.get(at..)?).take_while(|u| *u != 0).collect();
    String::from_utf16(&units).ok()
}

fn non_empty(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.is_empty())
}

fn link_info_path(info: &[u8]) -> Option<String> {
    let header = u32_at(info, 4)? as usize;
    if u32_at(info, 8)? & 1 == 0 {
        return None;
    }
    let (base, suffix) = if header >= 0x24 {
        (
            wide_z(info, u32_at(info, 28)? as usize)?,
            wide_z(info, u32_at(info, 32)? as usize).unwrap_or_default(),
        )
    } else {
        (
            ansi_z(info, u32_at(info, 16)? as usize)?,
            ansi_z(info, u32_at(info, 24)? as usize).unwrap_or_default(),
        )
    };
    non_empty(Some(base + &suffix))
}

// Environment blocks hold a 260 byte ANSI path followed by the same path in UTF-16
fn block_path(block: &[u8]) -> Option<String> {
    non_empty(wide_z(block.get(8 + 260..8 + 260 + 520)?, 0))
}

pub fn parse(bytes: &[u8]) -> Option<Shortcut> {
    if u32_at(bytes, 0)? as usize != HEADER_SIZE {
        return None;
    }
    let flags = u32_at(bytes, 0x14)?;
    let mut at = HEADER_SIZE;
    if flags & HAS_ID_LIST != 0 {
        at += 2 + u16_at(bytes, at)?;
    }
    let mut shortcut = Shortcut {
        icon_index: u32_at(bytes, ICON_INDEX)? as i32,
        ..Shortcut::default()
    };
    if flags & HAS_LINK_INFO != 0 {
        let size = u32_at(bytes, at)? as usize;
        shortcut.target = link_info_path(bytes.get(at..at + size)?);
        at += size;
    }
    let unit = if flags & IS_UNICODE != 0 { 2 } else { 1 };
    for flag in STRING_FLAGS.into_iter().filter(|f| flags & f != 0) {
        let count = u16_at(bytes, at)?;
        let text = bytes.get(at + 2..at + 2 + count * unit)?;
        if flag == HAS_ICON_LOCATION {
            shortcut.icon = non_empty(if unit == 2 {
                String::from_utf16(&units(text).collect::<Vec<_>>()).ok()
            } else {
                text.is_ascii()
                    .then(|| String::from_utf8_lossy(text).into_owned())
            });
        }
        at += 2 + count * unit;
    }
    while let Some(size) = u32_at(bytes, at).map(|s| s as usize).filter(|s| *s >= 8) {
        let block = bytes.get(at..at + size)?;
        match u32_at(block, 4)? {
            ENVIRONMENT_BLOCK if flags & HAS_EXP_STRING != 0 => {
                shortcut.target = block_path(block).or(shortcut.target);
            }
            ICON_ENVIRONMENT_BLOCK => shortcut.icon = block_path(block).or(shortcut.icon),
            _ => {}
        }
        at += size;
    }
    Some(shortcut)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    fn header(flags: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER_SIZE];
        bytes[..4].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        bytes[0x14..0x18].copy_from_slice(&flags.to_le_bytes());
        bytes
    }

    fn link_info(base: &str, suffix: &str) -> Vec<u8> {
        let base = wide(base);
        let suffix = wide(suffix);
        let header = 0x24u32;
        let base_at = header + 2;
        let suffix_at = base_at + base.len() as u32;
        let size = suffix_at + suffix.len() as u32;
        let mut info = Vec::new();
        for field in [size, header, 1, 0, 0, 0, 0, base_at, suffix_at] {
            info.extend(field.to_le_bytes());
        }
        info.extend([0, 0]);
        info.extend(base);
        info.extend(suffix);
        info
    }

    fn counted(text: &str) -> Vec<u8> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut bytes = (units.len() as u16).to_le_bytes().to_vec();
        bytes.extend(units.iter().flat_map(|u| u.to_le_bytes()));
        bytes
    }

    #[test]
    fn reads_target_and_icon() {
        let mut bytes = header(HAS_ID_LIST | HAS_LINK_INFO | HAS_ICON_LOCATION | IS_UNICODE | 0x20);
        bytes.extend(4u16.to_le_bytes());
        bytes.extend([1, 2, 3, 4]);
        bytes.extend(link_info(r"C:\Program Files\", r"Zed\zed.exe"));
        bytes.extend(counted("--new"));
        bytes.extend(counted(r"C:\icons\zed.ico"));
        bytes.extend([0u8; 4]);
        assert_eq!(
            parse(&bytes),
            Some(Shortcut {
                target: Some(r"C:\Program Files\Zed\zed.exe".into()),
                icon: Some(r"C:\icons\zed.ico".into()),
                icon_index: 0,
            })
        );
    }

    #[test]
    fn environment_block_wins() {
        let mut bytes = header(HAS_LINK_INFO | HAS_EXP_STRING | IS_UNICODE);
        bytes.extend(link_info(r"C:\Windows\explorer.exe", ""));
        let mut block = Vec::new();
        block.extend(788u32.to_le_bytes());
        block.extend(ENVIRONMENT_BLOCK.to_le_bytes());
        block.extend([0u8; 260]);
        let mut path = wide(r"%windir%\explorer.exe");
        path.resize(520, 0);
        block.extend(path);
        bytes.extend(block);
        bytes.extend([0u8; 4]);
        let shortcut = parse(&bytes).unwrap();
        assert_eq!(shortcut.target.as_deref(), Some(r"%windir%\explorer.exe"));
    }

    #[test]
    fn id_list_only_has_no_target() {
        let mut bytes = header(HAS_ID_LIST);
        bytes.extend(2u16.to_le_bytes());
        bytes.extend([0, 0]);
        assert_eq!(parse(&bytes), Some(Shortcut::default()));
        assert_eq!(parse(&[0u8; 8]), None);
    }
}
