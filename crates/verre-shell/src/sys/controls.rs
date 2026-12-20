use windows::core::{w, Interface, Result, BSTR, HSTRING};
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
    GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
};

use super::window::notify_controls_changed;

pub struct Radios {
    wifi: Option<Radio>,
    bluetooth: Option<Radio>,
    tokens: Vec<(Radio, i64)>,
}

impl Radios {
    pub fn open() -> Self {
        let mut radios = Self {
            wifi: None,
            bluetooth: None,
            tokens: Vec::new(),
        };
        let _ = Radio::RequestAccessAsync().and_then(|op| op.join());
        let Ok(list) = Radio::GetRadiosAsync().and_then(|op| op.join()) else {
            return radios;
        };
        for radio in list {
            let handler = TypedEventHandler::new(|_, _| {
                notify_controls_changed();
                Ok(())
            });
            if let Ok(token) = radio.StateChanged(&handler) {
                radios.tokens.push((radio.clone(), token));
            }
            match radio.Kind() {
                Ok(RadioKind::WiFi) if radios.wifi.is_none() => radios.wifi = Some(radio),
                Ok(RadioKind::Bluetooth) if radios.bluetooth.is_none() => {
                    radios.bluetooth = Some(radio)
                }
                _ => {}
            }
        }
        radios
    }

    fn state(radio: &Option<Radio>) -> Option<bool> {
        radio.as_ref()?.State().ok().map(|s| s == RadioState::On)
    }

    pub fn wifi(&self) -> Option<bool> {
        Self::state(&self.wifi)
    }

    pub fn bluetooth(&self) -> Option<bool> {
        Self::state(&self.bluetooth)
    }

    fn set(radio: &Option<Radio>, on: bool) {
        let state = if on { RadioState::On } else { RadioState::Off };
        if let Some(radio) = radio {
            if let Err(e) = radio.SetStateAsync(state).and_then(|op| op.join()) {
                log::warn!("radio switch failed: {e}");
            }
        }
    }

    pub fn set_wifi(&self, on: bool) {
        Self::set(&self.wifi, on);
    }

    pub fn set_bluetooth(&self, on: bool) {
        Self::set(&self.bluetooth, on);
    }
}

impl Drop for Radios {
    fn drop(&mut self) {
        for (radio, token) in &self.tokens {
            let _ = radio.RemoveStateChanged(*token);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

pub struct Media {
    manager: SessionManager,
    token: i64,
    session: Option<(Session, i64, i64)>,
}

impl Media {
    pub fn open() -> Result<Self> {
        let manager = SessionManager::RequestAsync()?.join()?;
        let token = manager.CurrentSessionChanged(&TypedEventHandler::new(|_, _| {
            notify_controls_changed();
            Ok(())
        }))?;
        let mut media = Self {
            manager,
            token,
            session: None,
        };
        media.attach();
        Ok(media)
    }

    fn detach(&mut self) {
        if let Some((session, properties, playback)) = self.session.take() {
            let _ = session.RemoveMediaPropertiesChanged(properties);
            let _ = session.RemovePlaybackInfoChanged(playback);
        }
    }

    // Follows the current session, called again whenever something changed
    pub fn attach(&mut self) {
        let current = self.manager.GetCurrentSession().ok();
        if current.as_ref().map(Interface::as_raw)
            == self.session.as_ref().map(|(s, _, _)| s.as_raw())
        {
            return;
        }
        self.detach();
        let Some(session) = current else { return };
        let properties = session.MediaPropertiesChanged(&TypedEventHandler::new(|_, _| {
            notify_controls_changed();
            Ok(())
        }));
        let playback = session.PlaybackInfoChanged(&TypedEventHandler::new(|_, _| {
            notify_controls_changed();
            Ok(())
        }));
        if let (Ok(properties), Ok(playback)) = (properties, playback) {
            self.session = Some((session, properties, playback));
        }
    }

    pub fn now_playing(&self) -> Option<NowPlaying> {
        let (session, _, _) = self.session.as_ref()?;
        let properties = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let title = properties.Title().ok()?.to_string_lossy();
        if title.is_empty() {
            return None;
        }
        let playing = session
            .GetPlaybackInfo()
            .and_then(|info| info.PlaybackStatus())
            .is_ok_and(|status| status == PlaybackStatus::Playing);
        Some(NowPlaying {
            title,
            artist: properties
                .Artist()
                .map(|a| a.to_string_lossy())
                .unwrap_or_default(),
            playing,
        })
    }

    fn session(&self) -> Option<&Session> {
        self.session.as_ref().map(|(s, _, _)| s)
    }

    pub fn toggle(&self) {
        if let Some(op) = self
            .session()
            .and_then(|s| s.TryTogglePlayPauseAsync().ok())
        {
            let _ = op.join();
        }
    }

    pub fn next(&self) {
        if let Some(op) = self.session().and_then(|s| s.TrySkipNextAsync().ok()) {
            let _ = op.join();
        }
    }

    pub fn previous(&self) {
        if let Some(op) = self.session().and_then(|s| s.TrySkipPreviousAsync().ok()) {
            let _ = op.join();
        }
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        self.detach();
        let _ = self.manager.RemoveCurrentSessionChanged(self.token);
    }
}

// Laptop panels answer through WMI, external monitors through DDC/CI
pub enum Brightness {
    Wmi(IWbemServices),
    Ddc(Vec<PHYSICAL_MONITOR>),
}

fn wmi_first(services: &IWbemServices, query: &str) -> Option<IWbemClassObject> {
    // SAFETY: COM is initialised on this thread, the enumerator is released when dropped.
    unsafe {
        let objects = services
            .ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(query),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
            .ok()?;
        let mut found = [None];
        let mut count = 0;
        objects
            .Next(WBEM_INFINITE, &mut found, &mut count)
            .ok()
            .ok()?;
        found[0].take()
    }
}

fn wmi_get(object: &IWbemClassObject, name: &HSTRING) -> Option<VARIANT> {
    let mut value = VARIANT::default();
    // SAFETY: value is a valid out VARIANT, the name outlives the call.
    unsafe { object.Get(name, 0, &mut value, None, None) }.ok()?;
    Some(value)
}

impl Brightness {
    pub fn open() -> Option<Self> {
        Self::wmi().or_else(Self::ddc)
    }

    fn wmi() -> Option<Self> {
        // SAFETY: COM is initialised on this thread, all objects are reference counted.
        let services = unsafe {
            let locator: IWbemLocator =
                CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
            locator
                .ConnectServer(
                    &BSTR::from(r"ROOT\WMI"),
                    &BSTR::new(),
                    &BSTR::new(),
                    &BSTR::new(),
                    0,
                    &BSTR::new(),
                    None,
                )
                .ok()?
        };
        let brightness = Self::Wmi(services);
        brightness.get()?;
        Some(brightness)
    }

    fn ddc() -> Option<Self> {
        // SAFETY: the monitor array is sized by the first call and destroyed on drop.
        unsafe {
            let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
            let mut count = 0;
            GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).ok()?;
            let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
            GetPhysicalMonitorsFromHMONITOR(monitor, &mut monitors).ok()?;
            let brightness = Self::Ddc(monitors);
            brightness.get()?;
            Some(brightness)
        }
    }

    pub fn get(&self) -> Option<f32> {
        match self {
            Self::Wmi(services) => {
                let object = wmi_first(
                    services,
                    "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE",
                )?;
                let value = wmi_get(&object, &HSTRING::from("CurrentBrightness"))?;
                u32::try_from(&value).ok().map(|v| v as f32 / 100.0)
            }
            Self::Ddc(monitors) => {
                let monitor = monitors.first()?;
                let (mut min, mut current, mut max) = (0, 0, 0);
                // SAFETY: the handle belongs to the physical monitor array owned by self.
                let ok = unsafe {
                    GetMonitorBrightness(monitor.hPhysicalMonitor, &mut min, &mut current, &mut max)
                } != 0;
                (ok && max > min).then(|| (current - min) as f32 / (max - min) as f32)
            }
        }
    }

    pub fn set(&self, level: f32) {
        let level = level.clamp(0.0, 1.0);
        match self {
            Self::Wmi(services) => {
                if Self::wmi_set(services, (level * 100.0).round() as u8).is_none() {
                    log::warn!("brightness change through WMI failed");
                }
            }
            Self::Ddc(monitors) => {
                for monitor in monitors {
                    let (mut min, mut current, mut max) = (0, 0, 0);
                    // SAFETY: handles belong to the physical monitor array owned by self.
                    unsafe {
                        if GetMonitorBrightness(
                            monitor.hPhysicalMonitor,
                            &mut min,
                            &mut current,
                            &mut max,
                        ) != 0
                        {
                            let value = min + ((max - min) as f32 * level).round() as u32;
                            SetMonitorBrightness(monitor.hPhysicalMonitor, value);
                        }
                    }
                }
            }
        }
    }

    fn wmi_set(services: &IWbemServices, percent: u8) -> Option<()> {
        let instance = wmi_first(
            services,
            "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE",
        )?;
        let path = wmi_get(&instance, &HSTRING::from("__PATH"))?;
        let path = BSTR::try_from(&path).ok()?;
        // SAFETY: COM objects are reference counted, VARIANTs outlive the calls that read them.
        unsafe {
            let mut class = None;
            services
                .GetObject(
                    &BSTR::from("WmiMonitorBrightnessMethods"),
                    Default::default(),
                    None,
                    Some(&mut class),
                    None,
                )
                .ok()?;
            let mut signature = None;
            class?
                .GetMethod(
                    w!("WmiSetBrightness"),
                    0,
                    &mut signature,
                    std::ptr::null_mut(),
                )
                .ok()?;
            let params = signature?.SpawnInstance(0).ok()?;
            params.Put(w!("Timeout"), 0, &VARIANT::from(0u32), 0).ok()?;
            params
                .Put(w!("Brightness"), 0, &VARIANT::from(percent), 0)
                .ok()?;
            services
                .ExecMethod(
                    &path,
                    &BSTR::from("WmiSetBrightness"),
                    Default::default(),
                    None,
                    &params,
                    None,
                    None,
                )
                .ok()?;
        }
        Some(())
    }
}

impl Drop for Brightness {
    fn drop(&mut self) {
        if let Self::Ddc(monitors) = self {
            // SAFETY: destroys the handles obtained in ddc.
            let _ = unsafe { DestroyPhysicalMonitors(monitors) };
        }
    }
}

pub fn broadcast_theme_change() {
    // SAFETY: the string is a static wide literal, the call times out on hung windows.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("ImmersiveColorSet").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
}

pub struct HotkeyRegistration {
    hwnd: HWND,
    id: i32,
}

impl HotkeyRegistration {
    // Fails when another app already owns the combination
    pub fn register(hwnd: HWND, id: i32, modifiers: u32, key: u32) -> Option<Self> {
        // SAFETY: registers a hotkey for our own window, unregistered on drop.
        unsafe {
            RegisterHotKey(
                Some(hwnd),
                id,
                HOT_KEY_MODIFIERS(modifiers) | MOD_NOREPEAT,
                key,
            )
        }
        .ok()
        .map(|()| Self { hwnd, id })
    }
}

impl Drop for HotkeyRegistration {
    fn drop(&mut self) {
        // SAFETY: unregisters the hotkey registered in register.
        let _ = unsafe { UnregisterHotKey(Some(self.hwnd), self.id) };
    }
}
