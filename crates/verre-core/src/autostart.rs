use std::path::Path;

use windows_registry::{Key, Result, Type, CURRENT_USER};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_KEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const VALUE_NAME: &str = "Verre";
const FILE_NOT_FOUND: i32 = 0x8007_0002_u32 as i32;
const APPROVED_ENABLED: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Off,
    On,
    DisabledInTaskManager,
}

pub struct Autostart {
    run_key: String,
    approved_key: String,
}

impl Default for Autostart {
    fn default() -> Self {
        Self {
            run_key: RUN_KEY.into(),
            approved_key: APPROVED_KEY.into(),
        }
    }
}

fn ignore_missing<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.code().0 == FILE_NOT_FOUND => Ok(None),
        Err(e) => Err(e),
    }
}

fn open(path: &str) -> Result<Option<Key>> {
    ignore_missing(CURRENT_USER.open(path))
}

impl Autostart {
    pub fn state(&self) -> Result<State> {
        let Some(run) = open(&self.run_key)? else {
            return Ok(State::Off);
        };
        if ignore_missing(run.get_string(VALUE_NAME))?.is_none() {
            return Ok(State::Off);
        }
        let approved = match open(&self.approved_key)? {
            Some(key) => ignore_missing(key.get_bytes(VALUE_NAME))?,
            None => None,
        };
        // Task Manager marks a disabled entry with an odd first byte
        Ok(match approved {
            Some(bytes) if bytes.first().is_some_and(|b| b & 1 == 1) => {
                State::DisabledInTaskManager
            }
            _ => State::On,
        })
    }

    pub fn command(&self) -> Result<Option<String>> {
        match open(&self.run_key)? {
            Some(key) => ignore_missing(key.get_string(VALUE_NAME)),
            None => Ok(None),
        }
    }

    pub fn enable(&self, exe: &Path) -> Result<()> {
        CURRENT_USER
            .create(&self.run_key)?
            .set_string(VALUE_NAME, format!("\"{}\"", exe.display()))?;
        CURRENT_USER.create(&self.approved_key)?.set_bytes(
            VALUE_NAME,
            Type::Bytes,
            &APPROVED_ENABLED,
        )
    }

    pub fn disable(&self) -> Result<()> {
        for path in [&self.run_key, &self.approved_key] {
            ignore_missing(CURRENT_USER.create(path)?.remove_value(VALUE_NAME))?;
        }
        Ok(())
    }

    pub fn set(&self, on: bool, exe: &Path) -> Result<()> {
        if on {
            self.enable(exe)
        } else {
            self.disable()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestKeys {
        root: String,
        autostart: Autostart,
    }

    impl TestKeys {
        fn new(name: &str) -> Self {
            let root = format!(r"Software\Verre\Test-{name}-{}", std::process::id());
            let autostart = Autostart {
                run_key: format!(r"{root}\Run"),
                approved_key: format!(r"{root}\Approved"),
            };
            Self { root, autostart }
        }
    }

    impl Drop for TestKeys {
        fn drop(&mut self) {
            let _ = CURRENT_USER.remove_tree(&self.root);
        }
    }

    #[test]
    fn enable_and_disable() {
        let keys = TestKeys::new("toggle");
        let a = &keys.autostart;
        assert_eq!(a.state().unwrap(), State::Off);
        a.enable(Path::new(r"C:\Apps\verre.exe")).unwrap();
        assert_eq!(a.state().unwrap(), State::On);
        assert_eq!(
            a.command().unwrap().as_deref(),
            Some(r#""C:\Apps\verre.exe""#)
        );
        a.disable().unwrap();
        assert_eq!(a.state().unwrap(), State::Off);
        a.disable().unwrap();
    }

    #[test]
    fn respects_task_manager_disable() {
        let keys = TestKeys::new("approved");
        let a = &keys.autostart;
        a.enable(Path::new(r"C:\verre.exe")).unwrap();
        let mut disabled = [0u8; 12];
        disabled[0] = 3;
        CURRENT_USER
            .create(&a.approved_key)
            .unwrap()
            .set_bytes(VALUE_NAME, Type::Bytes, &disabled)
            .unwrap();
        assert_eq!(a.state().unwrap(), State::DisabledInTaskManager);
        a.enable(Path::new(r"C:\verre.exe")).unwrap();
        assert_eq!(a.state().unwrap(), State::On);
    }

    #[test]
    fn missing_approved_entry_counts_as_on() {
        let keys = TestKeys::new("noapproved");
        let a = &keys.autostart;
        CURRENT_USER
            .create(&a.run_key)
            .unwrap()
            .set_string(VALUE_NAME, r"C:\verre.exe")
            .unwrap();
        assert_eq!(a.state().unwrap(), State::On);
    }
}
