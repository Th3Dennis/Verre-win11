use std::cell::{Cell, RefCell};

use windows::core::{w, Result, GUID, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{SHAppBarMessage, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW,
    GetWindowThreadProcessId, IsWindow, KillTimer, PostMessageW, RegisterClassExW,
    RegisterWindowMessageW, SendMessageTimeoutW, SendNotifyMessageW, SetTimer, SetWindowPos, HICON,
    HWND_BOTTOM, HWND_BROADCAST, HWND_TOPMOST, SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, WINDOWPOS, WM_ACTIVATEAPP, WM_COMMAND, WM_CONTEXTMENU, WM_COPYDATA, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WM_USER, WM_WINDOWPOSCHANGING,
    WNDCLASSEXW, WS_CHILD, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use super::apps::{app_icon, icon_pixels, Icon};
use super::window::{push_event, set_self_broadcast, Event};

const TRAY_DATA: usize = 1;
const NIM_ADD: u32 = 0;
const NIM_MODIFY: u32 = 1;
const NIM_DELETE: u32 = 2;
const NIM_SETVERSION: u32 = 4;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const NIF_STATE: u32 = 0x8;
const NIF_GUID: u32 = 0x20;
const NIS_HIDDEN: u32 = 0x1;
const NIN_SELECT: u32 = WM_USER;
const FALLBACK_SIZE: u32 = 48;
const COLLECT_TIMER: usize = 1;
const QUIET_MS: u32 = 500;
const COLLECT_MS: u32 = 1500;

// NOTIFYICONDATAW as Shell_NotifyIcon sends it to the tray, handles truncated to 32 bits
#[repr(C)]
#[derive(Clone, Copy)]
struct NotifyIconData {
    size: u32,
    hwnd: u32,
    id: u32,
    flags: u32,
    callback: u32,
    icon: u32,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: GUID,
    balloon_icon: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TrayData {
    signature: u32,
    message: u32,
    nid: NotifyIconData,
}

#[derive(Clone)]
pub struct TrayIcon {
    hwnd: isize,
    id: u32,
    guid: Option<GUID>,
    callback: u32,
    version: u32,
    hidden: bool,
    pub tip: String,
    pub icon: Option<Icon>,
}

impl TrayIcon {
    fn matches(&self, nid: &NotifyIconData) -> bool {
        match (nid.flags & NIF_GUID != 0, self.guid) {
            (true, Some(guid)) => guid == nid.guid,
            _ => self.hwnd == nid.hwnd as isize && self.id == nid.id,
        }
    }

    fn owner(&self) -> HWND {
        HWND(self.hwnd as *mut _)
    }

    fn alive(&self) -> bool {
        // SAFETY: IsWindow accepts any handle value.
        unsafe { IsWindow(Some(self.owner())) }.as_bool()
    }

    fn update(&mut self, nid: &NotifyIconData) {
        if nid.flags & NIF_MESSAGE != 0 {
            self.callback = nid.callback;
        }
        if nid.flags & NIF_ICON != 0 {
            self.icon = icon_pixels(HICON(nid.icon as usize as *mut _));
        }
        if nid.flags & NIF_TIP != 0 {
            let len = nid
                .tip
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(nid.tip.len());
            self.tip = String::from_utf16_lossy(&nid.tip[..len]);
        }
        if nid.flags & NIF_STATE != 0 && nid.state_mask & NIS_HIDDEN != 0 {
            self.hidden = nid.state & NIS_HIDDEN != 0;
        }
    }

    // Sends what Explorer sends for a click, in the format the app asked for with NIM_SETVERSION
    pub fn click(&self, right: bool, x: i32, y: i32) {
        if !self.alive() || self.callback == 0 {
            return;
        }
        let mut pid = 0;
        // SAFETY: pid is a valid out pointer; the app may take the foreground to show its window or menu.
        unsafe {
            GetWindowThreadProcessId(self.owner(), Some(&mut pid));
            let _ = AllowSetForegroundWindow(pid);
        }
        let messages: &[u32] = match (right, self.version >= 4) {
            (false, true) => &[WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT],
            (false, false) => &[WM_LBUTTONDOWN, WM_LBUTTONUP],
            (true, true) => &[WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU],
            (true, false) => &[WM_RBUTTONDOWN, WM_RBUTTONUP],
        };
        for &message in messages {
            let (wparam, lparam) = if self.version >= 4 {
                let point = (x as u16 as usize) | ((y as u16 as usize) << 16);
                (
                    point,
                    (message as usize & 0xffff) | ((self.id as usize & 0xffff) << 16),
                )
            } else {
                (self.id as usize, message as usize)
            };
            // SAFETY: posts the callback message the app registered for its own window.
            let _ = unsafe {
                PostMessageW(
                    Some(self.owner()),
                    self.callback,
                    WPARAM(wparam),
                    LPARAM(lparam as isize),
                )
            };
        }
    }
}

// Apps are asked for their icons once our AppBar messages have settled, and none are sent until they answered.
// The host steps back for those messages, and icons sent in that moment would go straight to Explorer.
#[derive(Clone, Copy, PartialEq)]
enum Collect {
    Settling,
    Asked { place_later: bool },
    Done,
}

thread_local! {
    static ICONS: RefCell<Vec<TrayIcon>> = RefCell::default();
    static HOST: Cell<Option<HWND>> = const { Cell::new(None) };
    static COLLECT: Cell<Collect> = const { Cell::new(Collect::Done) };
}

pub fn tray_icons() -> Vec<TrayIcon> {
    ICONS.with_borrow_mut(|icons| {
        icons.retain(TrayIcon::alive);
        // Asked to register again, iCUE sends no icon and counts on Explorer still having it
        for icon in icons.iter_mut().filter(|i| !i.hidden && i.icon.is_none()) {
            icon.icon = app_icon(icon.owner(), FALLBACK_SIZE);
        }
        icons
            .iter()
            .filter(|i| !i.hidden && i.icon.is_some())
            .cloned()
            .collect()
    })
}

// Returns whether the change succeeded. Refusing changes to unknown icons makes most apps add them again in full,
// apps that only keep updating are taken from the update as long as Explorer accepted it and clicks can be passed on
fn handle_tray(data: &TrayData, accepted: bool) -> bool {
    let nid = &data.nid;
    ICONS.with_borrow_mut(|icons| {
        let index = icons.iter().position(|i| i.matches(nid));
        let complete =
            nid.hwnd != 0 && nid.flags & NIF_MESSAGE != 0 && nid.flags & (NIF_ICON | NIF_TIP) != 0;
        match (data.message, index) {
            (NIM_ADD | NIM_MODIFY, Some(i)) => icons[i].update(nid),
            (NIM_MODIFY, None) if !(accepted && complete) => return false,
            (NIM_ADD | NIM_MODIFY, None) => {
                let mut icon = TrayIcon {
                    hwnd: nid.hwnd as isize,
                    id: nid.id,
                    guid: (nid.flags & NIF_GUID != 0).then_some(nid.guid),
                    callback: 0,
                    version: 0,
                    hidden: false,
                    tip: String::new(),
                    icon: None,
                };
                icon.update(nid);
                icons.push(icon);
            }
            (NIM_DELETE, Some(i)) => {
                icons.remove(i);
            }
            (NIM_SETVERSION, Some(i)) => icons[i].version = nid.version,
            _ => return true,
        }
        push_event(Event::TrayChanged);
        index.is_some() || data.message != NIM_MODIFY
    })
}

fn explorer_tray(own: HWND) -> Option<HWND> {
    let mut after = None;
    // SAFETY: walks top level windows of the taskbar class, skipping our own.
    while let Ok(hwnd) = unsafe { FindWindowExW(None, after, w!("Shell_TrayWnd"), PCWSTR::null()) }
    {
        if hwnd != own {
            return Some(hwnd);
        }
        after = Some(hwnd);
    }
    None
}

fn forward(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let Some(explorer) = explorer_tray(hwnd) else {
        // SAFETY: unhandled message for our own window.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    let mut result = 0usize;
    // SAFETY: Explorer gets the message unchanged; WM_COPYDATA is marshalled by the system.
    unsafe {
        SendMessageTimeoutW(
            explorer,
            msg,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut result),
        )
    };
    LRESULT(result as isize)
}

// Shell_NotifyIcon and SHAppBarMessage talk to the topmost Shell_TrayWnd, so we see every icon and pass all of it on to Explorer
extern "system" fn tray_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COPYDATA if lparam.0 != 0 => {
            // SAFETY: WM_COPYDATA carries a COPYDATASTRUCT that stays valid during this call.
            let copy = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
            if copy.dwData == TRAY_DATA && !copy.lpData.is_null() {
                let mut data: TrayData = unsafe { std::mem::zeroed() };
                let len = (copy.cbData as usize).min(size_of::<TrayData>());
                // SAFETY: copies at most cbData bytes from the sender's buffer into a zeroed struct.
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        copy.lpData as *const u8,
                        &mut data as *mut TrayData as *mut u8,
                        len,
                    )
                };
                let accepted = forward(hwnd, msg, wparam, lparam).0 != 0;
                // Explorer may raise its taskbar over us here, and apps that replace their icon send the new one next
                if matches!(COLLECT.get(), Collect::Asked { .. }) {
                    set_order(hwnd, HWND_TOPMOST);
                }
                return LRESULT(handle_tray(&data, accepted) as isize);
            }
            forward(hwnd, msg, wparam, lparam)
        }
        // Explorer and some apps try to show the taskbar window; ours stays invisible
        WM_WINDOWPOSCHANGING if lparam.0 != 0 => {
            // SAFETY: WM_WINDOWPOSCHANGING passes a writable WINDOWPOS.
            let pos = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
            pos.flags &= !windows::Win32::UI::WindowsAndMessaging::SWP_SHOWWINDOW;
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == COLLECT_TIMER => {
            // SAFETY: stops the timer of our own window.
            let _ = unsafe { KillTimer(Some(hwnd), COLLECT_TIMER) };
            match COLLECT.get() {
                Collect::Settling => {
                    COLLECT.set(Collect::Asked { place_later: false });
                    set_collect_timer(hwnd, COLLECT_MS);
                    broadcast_taskbar_created();
                }
                Collect::Asked { place_later } => {
                    COLLECT.set(Collect::Done);
                    if place_later {
                        push_event(Event::DisplayChanged);
                    }
                }
                Collect::Done => {}
            }
            LRESULT(0)
        }
        WM_COPYDATA | WM_ACTIVATEAPP | WM_COMMAND => forward(hwnd, msg, wparam, lparam),
        _ if msg >= WM_USER => forward(hwnd, msg, wparam, lparam),
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

type WndProc = extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

extern "system" fn notify_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: default handling for the empty notification area child.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn broadcast_taskbar_created() {
    // SAFETY: registers a well known message name and broadcasts it without waiting.
    unsafe {
        let msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        set_self_broadcast(true);
        let _ = SendNotifyMessageW(HWND_BROADCAST, msg, WPARAM(0), LPARAM(0));
        set_self_broadcast(false);
    }
}

pub struct TrayHost {
    hwnd: HWND,
}

impl TrayHost {
    pub fn start() -> Result<Self> {
        // SAFETY: class names are static strings, both windows are destroyed on drop.
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let procs: [(PCWSTR, WndProc); 2] = [
                (w!("Shell_TrayWnd"), tray_wndproc),
                (w!("TrayNotifyWnd"), notify_wndproc),
            ];
            for (class, proc) in procs {
                let wc = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(proc),
                    hInstance: instance,
                    lpszClassName: class,
                    ..Default::default()
                };
                RegisterClassExW(&wc);
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                w!("Shell_TrayWnd"),
                PCWSTR::null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            CreateWindowExW(
                Default::default(),
                w!("TrayNotifyWnd"),
                PCWSTR::null(),
                WS_CHILD,
                0,
                0,
                0,
                0,
                Some(hwnd),
                None,
                Some(instance),
                None,
            )?;
            hwnd
        };
        let host = Self { hwnd };
        HOST.set(Some(hwnd));
        host.raise();
        COLLECT.set(Collect::Settling);
        set_collect_timer(hwnd, QUIET_MS);
        log::info!("tray host started");
        Ok(host)
    }

    // Explorer raises its own taskbar now and then; ours has to stay first in z order
    pub fn raise(&self) {
        set_order(self.hwnd, HWND_TOPMOST);
    }
}

fn set_collect_timer(host: HWND, delay: u32) {
    // SAFETY: sets a timer on our own window, an existing one starts over.
    unsafe { SetTimer(Some(host), COLLECT_TIMER, delay, None) };
}

// Whether the bars have to wait with placing themselves again, a DisplayChanged event follows then
pub fn hold_placement() -> bool {
    let hold = matches!(COLLECT.get(), Collect::Asked { .. });
    if hold {
        COLLECT.set(Collect::Asked { place_later: true });
    }
    hold
}

fn set_order(hwnd: HWND, after: HWND) {
    let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    // SAFETY: changes only the z order of our own hidden window.
    let _ = unsafe { SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, flags) };
}

// Passing AppBar messages on works for other programs, but our own ABM_SETPOS has no effect that way.
// So the host steps behind Explorer's taskbar while we talk to it about our own bars.
pub fn appbar_message(message: u32, data: &mut APPBARDATA) -> usize {
    let host = HOST.get();
    if let Some(host) = host {
        set_order(host, HWND_BOTTOM);
    }
    // SAFETY: data is a valid APPBARDATA for the whole call.
    let result = unsafe { SHAppBarMessage(message, data) };
    if let Some(host) = host {
        set_order(host, HWND_TOPMOST);
        if COLLECT.get() == Collect::Settling {
            set_collect_timer(host, QUIET_MS);
        }
    }
    result
}

impl Drop for TrayHost {
    fn drop(&mut self) {
        HOST.set(None);
        COLLECT.set(Collect::Done);
        // SAFETY: destroys our own window, its child goes with it.
        let _ = unsafe { DestroyWindow(self.hwnd) };
        ICONS.with_borrow_mut(Vec::clear);
        // Apps add their icons to Explorer again; it already has them, as every change was passed on
        broadcast_taskbar_created();
        log::info!("tray host stopped");
    }
}

pub fn cursor_point() -> (i32, i32) {
    let mut point = POINT::default();
    // SAFETY: point is a valid out pointer.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut point) };
    (point.x, point.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(message: u32, id: u32, flags: u32, accepted: bool) -> bool {
        // SAFETY: plain integers, all zero is a valid value.
        let mut data: TrayData = unsafe { std::mem::zeroed() };
        data.message = message;
        data.nid.hwnd = 1;
        data.nid.id = id;
        data.nid.flags = flags;
        handle_tray(&data, accepted)
    }

    #[test]
    fn unknown_updates_are_refused_and_complete_ones_kept() {
        let full = NIF_MESSAGE | NIF_TIP;
        let count = || ICONS.with_borrow(Vec::len);
        assert!(!send(NIM_MODIFY, 1, NIF_TIP, true));
        assert!(!send(NIM_MODIFY, 1, full, false));
        assert_eq!(count(), 0);
        assert!(!send(NIM_MODIFY, 1, full, true));
        assert_eq!(count(), 1);
        assert!(send(NIM_MODIFY, 1, full, true));
        assert!(send(NIM_ADD, 1, full, true));
        assert_eq!(count(), 1);
        assert!(send(NIM_DELETE, 1, 0, true));
        assert_eq!(count(), 0);
    }
}
