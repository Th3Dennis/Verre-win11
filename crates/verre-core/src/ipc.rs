pub const MSG_WINDOW_CLASS: &str = "VerreShellMsg";
pub const SINGLE_INSTANCE_MUTEX: &str = "Local\\Verre.Shell";
pub const SETTINGS_MUTEX: &str = "Local\\Verre.Settings";
pub const SETTINGS_TITLE: &str = "Verre Settings";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    ConfigChanged,
    Enable,
    Disable,
    Quit,
    ToggleControlCenter,
}

impl Message {
    pub const ALL: [Self; 5] = [
        Self::ConfigChanged,
        Self::Enable,
        Self::Disable,
        Self::Quit,
        Self::ToggleControlCenter,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::ConfigChanged => "Verre.ConfigChanged",
            Self::Enable => "Verre.Enable",
            Self::Disable => "Verre.Disable",
            Self::Quit => "Verre.Quit",
            Self::ToggleControlCenter => "Verre.ToggleControlCenter",
        }
    }
}
