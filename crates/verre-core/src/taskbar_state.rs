use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

// Written before the taskbar is hidden and removed after it is restored, so a leftover file means an unclean exit
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskbarState {
    pub original: u32,
}

impl TaskbarState {
    pub fn load(path: &Path) -> Option<Self> {
        toml::from_str(&fs::read_to_string(path).ok()?).ok()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, toml::to_string(self).map_err(io::Error::other)?)
    }

    pub fn clear(path: &Path) -> io::Result<()> {
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_clear() {
        let dir = std::env::temp_dir().join(format!("verre-taskbar-{}", std::process::id()));
        let path = dir.join("taskbar.toml");
        assert_eq!(TaskbarState::load(&path), None);
        let state = TaskbarState { original: 2 };
        state.save(&path).unwrap();
        assert_eq!(TaskbarState::load(&path), Some(state));
        TaskbarState::clear(&path).unwrap();
        TaskbarState::clear(&path).unwrap();
        assert_eq!(TaskbarState::load(&path), None);
    }
}
