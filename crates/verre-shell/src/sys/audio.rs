use windows::core::{implement, Result, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::{
    eConsole, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
    IMMNotificationClient_Impl, MMDeviceEnumerator, AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL, STGM_READ};

use super::window::{notify_audio_device_changed, notify_volume_changed};

#[implement(IAudioEndpointVolumeCallback)]
struct VolumeCallback;

impl IAudioEndpointVolumeCallback_Impl for VolumeCallback_Impl {
    fn OnNotify(&self, _data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        notify_volume_changed();
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct DeviceCallback;

impl IMMNotificationClient_Impl for DeviceCallback_Impl {
    fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> Result<()> {
        Ok(())
    }

    fn OnDeviceAdded(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDeviceRemoved(&self, _id: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _id: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole {
            notify_audio_device_changed();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Volume {
    pub level: f32,
    pub muted: bool,
}

struct Endpoint {
    volume: IAudioEndpointVolume,
    callback: IAudioEndpointVolumeCallback,
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // SAFETY: unregisters the callback registered in Audio::endpoint.
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.callback) };
    }
}

// Default output device volume with change callbacks posted to the main window
pub struct Audio {
    enumerator: IMMDeviceEnumerator,
    devices: IMMNotificationClient,
    endpoint: Option<Endpoint>,
}

impl Audio {
    pub fn new() -> Result<Self> {
        // SAFETY: COM is initialised on this thread, callbacks are unregistered on drop.
        unsafe {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let devices: IMMNotificationClient = DeviceCallback.into();
            enumerator.RegisterEndpointNotificationCallback(&devices)?;
            let mut audio = Self {
                enumerator,
                devices,
                endpoint: None,
            };
            audio.reconnect();
            Ok(audio)
        }
    }

    fn endpoint(&self) -> Result<Endpoint> {
        // SAFETY: COM objects are owned by the returned Endpoint.
        unsafe {
            let device = self.enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let volume: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
            let callback: IAudioEndpointVolumeCallback = VolumeCallback.into();
            volume.RegisterControlChangeNotify(&callback)?;
            Ok(Endpoint { volume, callback })
        }
    }

    pub fn reconnect(&mut self) {
        self.endpoint = None;
        self.endpoint = self.endpoint().ok();
    }

    pub fn set_volume(&self, level: f32) {
        if let Some(endpoint) = &self.endpoint {
            // SAFETY: plain setter on a live endpoint.
            let _ = unsafe {
                endpoint
                    .volume
                    .SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null())
            };
        }
    }

    pub fn set_mute(&self, muted: bool) {
        if let Some(endpoint) = &self.endpoint {
            // SAFETY: plain setter on a live endpoint.
            let _ = unsafe { endpoint.volume.SetMute(muted, std::ptr::null()) };
        }
    }

    pub fn device_name(&self) -> Option<String> {
        // SAFETY: the property store is released when dropped.
        unsafe {
            let device = self
                .enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok()?;
            let store = device.OpenPropertyStore(STGM_READ).ok()?;
            let name = store.GetValue(&PKEY_Device_FriendlyName).ok()?.to_string();
            (!name.is_empty()).then_some(name)
        }
    }

    pub fn volume(&self) -> Option<Volume> {
        let endpoint = self.endpoint.as_ref()?;
        // SAFETY: plain getters on a live endpoint.
        unsafe {
            Some(Volume {
                level: endpoint.volume.GetMasterVolumeLevelScalar().ok()?,
                muted: endpoint.volume.GetMute().ok()?.as_bool(),
            })
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.endpoint = None;
        // SAFETY: unregisters the client registered in new.
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.devices)
        };
    }
}
