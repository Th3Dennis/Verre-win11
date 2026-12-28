use std::path::{Path, PathBuf};

use windows::core::{Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, SYSTEMTIME};
use windows::Win32::Globalization::{
    GetDateFormatEx, GetLocaleInfoEx, GetTimeFormatEx, LOCALE_IFIRSTDAYOFWEEK, TIME_FORMAT_FLAGS,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Power::{
    GetSystemPowerStatus, RegisterPowerSettingNotification, SetSuspendState,
    UnregisterPowerSettingNotification, HPOWERNOTIFY, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::Shutdown::{
    ExitWindowsEx, LockWorkStation, EWX_LOGOFF, SHUTDOWN_REASON,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::SystemServices::{
    GUID_ACDC_POWER_SOURCE, GUID_BATTERY_PERCENTAGE_REMAINING,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
    VIRTUAL_KEY, VK_LWIN,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, MessageBoxW,
    DEVICE_NOTIFY_WINDOW_HANDLE, EVENT_SYSTEM_FOREGROUND, IDYES, MB_ICONQUESTION, MB_SETFOREGROUND,
    MB_TOPMOST, MB_YESNO, SW_SHOWNORMAL, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

use super::window::notify_foreground_changed;

pub fn init_com() {
    // SAFETY: initialises COM once on the calling thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForegroundWindow {
    pub pid: u32,
    pub class: String,
    pub title: String,
    pub path: Option<PathBuf>,
}

pub(super) fn read_wide(f: impl FnOnce(&mut [u16]) -> i32) -> String {
    let mut buf = [0u16; 512];
    let len = f(&mut buf).clamp(0, buf.len() as i32) as usize;
    String::from_utf16_lossy(&buf[..len])
}

pub(super) fn process_path(pid: u32) -> Option<PathBuf> {
    // SAFETY: the handle is closed before returning, the buffer outlives the query.
    unsafe {
        let process: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(process);
        result.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(
            &buf[..len as usize],
        )))
    }
}

pub fn foreground_window() -> Option<ForegroundWindow> {
    // SAFETY: queries on a window handle that may vanish fail harmlessly.
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        Some(ForegroundWindow {
            pid,
            class: read_wide(|buf| GetClassNameW(hwnd, buf)),
            title: read_wide(|buf| GetWindowTextW(hwnd, buf)),
            path: process_path(pid),
        })
    }
}

// Pressing the Windows key may put the search app in front instead, it draws the search box of the Start menu
pub fn start_menu_open() -> bool {
    foreground_window()
        .and_then(|window| window.path)
        .and_then(|path| Some(path.file_name()?.to_ascii_lowercase()))
        .is_some_and(|name| name == "startmenuexperiencehost.exe" || name == "searchhost.exe")
}

// Display of the app in front; the desktop, the taskbar and our own windows do not count
pub fn foreground_monitor() -> Option<super::Monitor> {
    // SAFETY: queries on a window handle that may vanish fail harmlessly.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_invalid() {
        return None;
    }
    let mut pid = 0;
    // SAFETY: pid is a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // SAFETY: reads the class name of a window that may vanish.
    let class = read_wide(|buf| unsafe { GetClassNameW(hwnd, buf) });
    let ignored = [
        "Progman",
        "WorkerW",
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
    ];
    if pid == std::process::id() || ignored.contains(&class.as_str()) {
        return None;
    }
    super::window_monitor(hwnd)
}

fn query_string(block: &[u8], key: &str) -> Option<String> {
    let mut ptr = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: block holds the version resource, the returned pointer points into it.
    unsafe {
        if !VerQueryValueW(
            block.as_ptr().cast(),
            &HSTRING::from(key),
            &mut ptr,
            &mut len,
        )
        .as_bool()
            || len == 0
        {
            return None;
        }
        let text = PCWSTR(ptr as *const u16).to_string().ok()?;
        let text = text.trim().to_owned();
        (!text.is_empty()).then_some(text)
    }
}

pub fn file_description(path: &Path) -> Option<String> {
    let name = HSTRING::from(path.as_os_str());
    // SAFETY: the buffer is sized by GetFileVersionInfoSizeW and outlives all queries.
    let block = unsafe {
        let size = GetFileVersionInfoSizeW(&name, None);
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        GetFileVersionInfoW(&name, None, size, block.as_mut_ptr().cast()).ok()?;
        block
    };
    let mut ptr = std::ptr::null_mut();
    let mut len = 0u32;
    // SAFETY: Translation is an array of (language, codepage) u16 pairs inside block.
    let translations: Vec<(u16, u16)> = unsafe {
        if VerQueryValueW(
            block.as_ptr().cast(),
            &HSTRING::from("\\VarFileInfo\\Translation"),
            &mut ptr,
            &mut len,
        )
        .as_bool()
        {
            std::slice::from_raw_parts(ptr as *const [u16; 2], len as usize / 4)
                .iter()
                .map(|[lang, cp]| (*lang, *cp))
                .collect()
        } else {
            Vec::new()
        }
    };
    translations
        .into_iter()
        .chain([(0x0409, 0x04b0), (0x0409, 0x04e4)])
        .find_map(|(lang, cp)| {
            query_string(
                &block,
                &format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\FileDescription"),
            )
        })
}

pub struct ForegroundHook(HWINEVENTHOOK);

unsafe extern "system" fn foreground_callback(
    _hook: HWINEVENTHOOK,
    _event: u32,
    _hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    notify_foreground_changed();
}

impl ForegroundHook {
    pub fn install() -> Self {
        // SAFETY: out of context hook delivered on this thread's message loop.
        Self(unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                None,
                Some(foreground_callback),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        })
    }
}

impl Drop for ForegroundHook {
    fn drop(&mut self) {
        // SAFETY: removes the hook installed in install.
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

pub fn battery() -> Option<Battery> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: status is a valid out pointer.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    if status.BatteryFlag & 128 != 0 || status.BatteryFlag == 255 || status.BatteryLifePercent > 100
    {
        return None;
    }
    Some(Battery {
        percent: status.BatteryLifePercent,
        charging: status.ACLineStatus == 1,
    })
}

pub struct PowerNotifications(Vec<HPOWERNOTIFY>);

impl PowerNotifications {
    pub fn register(hwnd: HWND) -> Self {
        let handles = [GUID_BATTERY_PERCENTAGE_REMAINING, GUID_ACDC_POWER_SOURCE]
            .iter()
            .filter_map(|guid| {
                // SAFETY: notifications go to our own window and are unregistered on drop.
                unsafe {
                    RegisterPowerSettingNotification(
                        HANDLE(hwnd.0),
                        guid,
                        DEVICE_NOTIFY_WINDOW_HANDLE,
                    )
                }
                .ok()
            })
            .collect();
        Self(handles)
    }
}

impl Drop for PowerNotifications {
    fn drop(&mut self) {
        for handle in &self.0 {
            // SAFETY: each handle was returned by RegisterPowerSettingNotification.
            let _ = unsafe { UnregisterPowerSettingNotification(*handle) };
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub second: u16,
    pub millis: u16,
    raw: SYSTEMTIME,
}

pub fn local_time() -> LocalTime {
    // SAFETY: plain query without pointers.
    let raw = unsafe { GetLocalTime() };
    LocalTime {
        second: raw.wSecond,
        millis: raw.wMilliseconds,
        raw,
    }
}

impl LocalTime {
    pub fn date(&self) -> (i32, u32, u32) {
        let raw = &self.raw;
        (
            i32::from(raw.wYear),
            u32::from(raw.wMonth),
            u32::from(raw.wDay),
        )
    }

    pub fn clock(&self) -> (u32, u32) {
        (u32::from(self.raw.wHour), u32::from(self.raw.wMinute))
    }

    pub fn on(year: i32, month: u32, day: u32) -> Self {
        let raw = SYSTEMTIME {
            wYear: year as u16,
            wMonth: month as u16,
            wDay: day as u16,
            ..Default::default()
        };
        Self {
            second: 0,
            millis: 0,
            raw,
        }
    }
}

// 0 is Monday, matching LOCALE_IFIRSTDAYOFWEEK
pub fn first_day_of_week() -> u32 {
    let mut buf = [0u16; 4];
    // SAFETY: the buffer outlives the call and its length is passed along.
    let len = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK, Some(&mut buf)) };
    match len {
        2.. => u32::from(buf[0]).saturating_sub(u32::from(b'0')).min(6),
        _ => 0,
    }
}

fn format_with(f: impl FnOnce(&mut [u16]) -> i32) -> String {
    let mut buf = [0u16; 128];
    let len = f(&mut buf).clamp(1, buf.len() as i32) as usize - 1;
    String::from_utf16_lossy(&buf[..len])
}

pub fn format_date(time: &LocalTime, pattern: &str) -> String {
    let pattern = HSTRING::from(pattern);
    // SAFETY: the time, pattern and buffer outlive the call.
    format_with(|buf| unsafe {
        GetDateFormatEx(
            PCWSTR::null(),
            Default::default(),
            Some(&time.raw),
            &pattern,
            Some(buf),
            PCWSTR::null(),
        )
    })
}

pub fn format_time(time: &LocalTime, pattern: &str) -> String {
    let pattern = HSTRING::from(pattern);
    // SAFETY: the time, pattern and buffer outlive the call.
    format_with(|buf| unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_FORMAT_FLAGS(0),
            Some(&time.raw),
            &pattern,
            Some(buf),
        )
    })
}

pub(super) fn key(vk: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    KEYBD_EVENT_FLAGS(0)
                },
                ..Default::default()
            },
        },
    }
}

pub fn press_win_with(letter: char) {
    let vk = VIRTUAL_KEY(letter.to_ascii_uppercase() as u16);
    let inputs = [
        key(VK_LWIN, false),
        key(vk, false),
        key(vk, true),
        key(VK_LWIN, true),
    ];
    // SAFETY: inputs is a valid slice of keyboard INPUT structs.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

pub fn shell_open(target: &str) {
    // SAFETY: the target string outlives the call.
    unsafe {
        ShellExecuteW(
            None,
            &HSTRING::from("open"),
            &HSTRING::from(target),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
}

pub fn confirm(owner: HWND, text: &str) -> bool {
    // SAFETY: owner is our own window, strings outlive the call.
    unsafe {
        MessageBoxW(
            Some(owner),
            &HSTRING::from(text),
            &HSTRING::from("Verre"),
            MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND,
        ) == IDYES
    }
}

pub fn sleep() -> bool {
    // SAFETY: requests a normal suspend, no pointers involved.
    unsafe { SetSuspendState(false.into(), false.into(), false.into()) != 0 }
}

pub fn lock() -> Result<()> {
    // SAFETY: no arguments.
    unsafe { LockWorkStation() }
}

pub fn log_out() -> Result<()> {
    // SAFETY: logs off the current user, no privilege needed.
    unsafe { ExitWindowsEx(EWX_LOGOFF, SHUTDOWN_REASON(0)) }
}

// Honours both our own setting and the Windows "Animation effects" switch
pub fn motion_allowed(reduce_motion: bool) -> bool {
    if reduce_motion {
        return false;
    }
    let mut enabled = windows::core::BOOL(1);
    // SAFETY: enabled is a valid BOOL out pointer for this query.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut _ as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    enabled.as_bool()
}
