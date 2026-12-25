use std::fs;
use std::path::PathBuf;

use windows_registry::CURRENT_USER;

const PIN_DIR: &str = r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar";
const TASKBAND_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband";

// Shortcuts pinned to the Windows taskbar, in taskbar order. Store apps have no shortcut there and are left out
pub fn taskbar_pins() -> Vec<PathBuf> {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Vec::new();
    };
    let dir = PathBuf::from(appdata).join(PIN_DIR);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let links: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")))
        .collect();
    let favorites = CURRENT_USER
        .open(TASKBAND_KEY)
        .and_then(|key| key.get_bytes("Favorites"))
        .unwrap_or_default();
    order_by_favorites(links, &favorites)
}

// The Favorites blob names every pinned shortcut file in taskbar order, at any byte offset
fn order_by_favorites(mut links: Vec<PathBuf>, favorites: &[u8]) -> Vec<PathBuf> {
    let position = |path: &PathBuf| {
        let name: Vec<u8> = path
            .file_name()
            .map(|n| {
                n.to_string_lossy()
                    .encode_utf16()
                    .flat_map(u16::to_le_bytes)
                    .collect()
            })
            .unwrap_or_default();
        if name.is_empty() {
            return usize::MAX;
        }
        favorites
            .windows(name.len())
            .position(|w| w == name.as_slice())
            .unwrap_or(usize::MAX)
    };
    links.sort_by_cached_key(|path| (position(path), path.clone()));
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(names: &[&str]) -> Vec<u8> {
        let mut bytes = vec![0u8; 7];
        for name in names {
            bytes.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
            bytes.extend([0u8; 13]);
        }
        bytes
    }

    #[test]
    fn follows_taskbar_order() {
        let links = vec![
            PathBuf::from("Firefox.lnk"),
            PathBuf::from("File Explorer.lnk"),
            PathBuf::from("Zed.lnk"),
        ];
        let ordered = order_by_favorites(links, &blob(&["File Explorer.lnk", "Firefox.lnk"]));
        let names: Vec<_> = ordered
            .iter()
            .map(|p| p.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["File Explorer.lnk", "Firefox.lnk", "Zed.lnk"]);
    }

    #[test]
    fn unknown_order_sorts_by_name() {
        let links = vec![PathBuf::from("b.lnk"), PathBuf::from("a.lnk")];
        assert_eq!(
            order_by_favorites(links, &[]),
            [PathBuf::from("a.lnk"), PathBuf::from("b.lnk")]
        );
    }
}
