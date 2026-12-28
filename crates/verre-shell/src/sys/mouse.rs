use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use verre_core::razer::{self, Query};
use windows::core::{Owned, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_GetFeature, HidD_SetFeature, GUID_DEVINTERFACE_HID,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

use super::window::notify_mouse_battery;
use super::Battery;

const ANSWER_DELAY: Duration = Duration::from_millis(31);
const TRIES: u32 = 4;

static READING: AtomicBool = AtomicBool::new(false);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseBattery {
    Missing,
    Asleep,
    Level(Battery),
}

fn device_paths() -> Vec<Vec<u16>> {
    let mut len = 0;
    // SAFETY: len and the buffer are valid out pointers, the list is a sequence of null terminated strings.
    let buffer = unsafe {
        let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
        let guid = &GUID_DEVINTERFACE_HID;
        if CM_Get_Device_Interface_List_SizeW(&mut len, guid, PCWSTR::null(), flags) != CR_SUCCESS {
            return Vec::new();
        }
        let mut buffer = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(guid, PCWSTR::null(), &mut buffer, flags) != CR_SUCCESS {
            return Vec::new();
        }
        buffer
    };
    buffer
        .split_inclusive(|c| *c == 0)
        .filter(|path| razer::is_mouse(&String::from_utf16_lossy(path)))
        .map(<[u16]>::to_vec)
        .collect()
}

fn ask(device: HANDLE, query: Query) -> Option<u8> {
    let request = razer::request(query);
    let len = request.len() as u32;
    for _ in 0..TRIES {
        let mut reply = [0; razer::REPORT_LEN];
        // SAFETY: both buffers live through the calls and have the given length.
        let received = unsafe {
            HidD_SetFeature(device, request.as_ptr().cast(), len) != 0 && {
                thread::sleep(ANSWER_DELAY);
                HidD_GetFeature(device, reply.as_mut_ptr().cast(), len) != 0
            }
        };
        if !received {
            return None;
        }
        if let Some(value) = razer::answer(query, &reply) {
            return Some(value);
        }
    }
    None
}

fn read(path: &[u16]) -> Option<Battery> {
    // SAFETY: path is null terminated, the handle is closed by Owned. No access rights are needed for feature reports.
    let device = unsafe {
        Owned::new(
            CreateFileW(
                PCWSTR(path.as_ptr()),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
            .inspect_err(|e| log::warn!("mouse not opened: {e}"))
            .ok()?,
        )
    };
    let level = ask(*device, Query::Level)?;
    Some(Battery {
        percent: razer::percent(level),
        charging: ask(*device, Query::Charging).is_some_and(|c| c != 0),
    })
}

// The mouse takes some 60 ms to answer, so a short lived thread asks and posts the result
pub fn read_mouse_battery() {
    if READING.swap(true, Ordering::AcqRel) {
        return;
    }
    let reader = thread::Builder::new().stack_size(64 * 1024).spawn(|| {
        let paths = device_paths();
        let state = match paths.iter().find_map(|path| read(path)) {
            Some(battery) => MouseBattery::Level(battery),
            None if paths.is_empty() => MouseBattery::Missing,
            None => MouseBattery::Asleep,
        };
        READING.store(false, Ordering::Release);
        notify_mouse_battery(state);
    });
    if let Err(e) = reader {
        READING.store(false, Ordering::Release);
        log::error!("mouse battery thread failed: {e}");
    }
}
