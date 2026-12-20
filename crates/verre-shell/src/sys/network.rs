use windows::core::Result;
use windows::Networking::Connectivity::{
    NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler,
};

use super::window::notify_network_changed;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Network {
    Offline,
    Wired,
    Wifi { bars: u8 },
}

pub fn network() -> Network {
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return Network::Offline;
    };
    let level = profile.GetNetworkConnectivityLevel();
    if level.is_err() || level == Ok(NetworkConnectivityLevel::None) {
        return Network::Offline;
    }
    if profile.IsWlanConnectionProfile().unwrap_or(false) {
        let bars = profile
            .GetSignalBars()
            .and_then(|bars| bars.Value())
            .unwrap_or(5);
        Network::Wifi { bars }
    } else {
        Network::Wired
    }
}

pub fn network_name() -> Option<String> {
    let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
    let name = profile.ProfileName().ok()?.to_string_lossy();
    (!name.is_empty()).then_some(name)
}

pub struct NetworkWatcher(i64);

impl NetworkWatcher {
    pub fn start() -> Result<Self> {
        let handler = NetworkStatusChangedEventHandler::new(|_| {
            notify_network_changed();
            Ok(())
        });
        NetworkInformation::NetworkStatusChanged(&handler).map(Self)
    }
}

impl Drop for NetworkWatcher {
    fn drop(&mut self) {
        let _ = NetworkInformation::RemoveNetworkStatusChanged(self.0);
    }
}
