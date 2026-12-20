use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::OnceLock;

use verre_core::ipc::Message;
use windows::core::{Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::NIN_SELECT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
    IsIconic, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
    SetForegroundWindow, ShowWindow, TranslateMessage, MSG, SM_CXSMICON, SW_RESTORE, WM_APP,
    WM_CLOSE, WM_CONTEXTMENU, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};

pub const TRAY_CALLBACK: u32 = WM_APP + 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Ipc(Message),
    TaskbarCreated,
    TrayOpen,
    TrayMenu { x: i32, y: i32 },
}

struct Registered {
    ipc: [(u32, Message); 4],
    taskbar_created: u32,
}

static REGISTERED: OnceLock<Registered> = OnceLock::new();

thread_local! {
    static EVENTS: RefCell<VecDeque<Event>> = RefCell::default();
}

fn register(name: &str) -> u32 {
    // SAFETY: the HSTRING outlives the call.
    unsafe { RegisterWindowMessageW(&HSTRING::from(name)) }
}

fn registered() -> &'static Registered {
    REGISTERED.get_or_init(|| Registered {
        ipc: Message::ALL.map(|m| (register(m.name()), m)),
        taskbar_created: register("TaskbarCreated"),
    })
}

fn low_word_point(value: usize) -> (i32, i32) {
    let x = (value & 0xffff) as u16 as i16;
    let y = ((value >> 16) & 0xffff) as u16 as i16;
    (x.into(), y.into())
}

fn translate(msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<Event> {
    if msg == TRAY_CALLBACK {
        // NOTIFYICON_VERSION_4 puts the event in the low word of lparam and the anchor point in wparam
        return match (lparam.0 & 0xffff) as u32 {
            NIN_SELECT | NIN_KEYSELECT => Some(Event::TrayOpen),
            WM_CONTEXTMENU => {
                let (x, y) = low_word_point(wparam.0);
                Some(Event::TrayMenu { x, y })
            }
            _ => None,
        };
    }
    if msg == WM_CLOSE {
        return Some(Event::Ipc(Message::Quit));
    }
    let registered = registered();
    if msg != 0 && msg == registered.taskbar_created {
        return Some(Event::TaskbarCreated);
    }
    registered
        .ipc
        .iter()
        .find(|(id, _)| *id != 0 && *id == msg)
        .map(|(_, message)| Event::Ipc(*message))
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match translate(msg, wparam, lparam) {
        Some(event) => {
            EVENTS.with_borrow_mut(|events| events.push_back(event));
            LRESULT(0)
        }
        // SAFETY: forwards the unmodified message to the default handler.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// Hidden top level window: unlike a message only window it receives TaskbarCreated and can own popup menus
pub struct MessageWindow(HWND);

impl MessageWindow {
    pub fn create(class: &str) -> Result<Self> {
        registered();
        // SAFETY: setting the awareness of our own process before any window exists.
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let class = HSTRING::from(class);
        // SAFETY: the class name outlives both calls and wndproc matches the WNDPROC signature.
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                lpszClassName: PCWSTR(class.as_ptr()),
                ..Default::default()
            };
            if RegisterClassExW(&wc) == 0 {
                return Err(Error::from_thread());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                &class,
                &class,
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
            Ok(Self(hwnd))
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.0
    }

    pub fn small_icon_size(&self) -> u32 {
        // SAFETY: the window handle is owned by self and still alive.
        unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(self.0)) as u32 }
    }
}

impl Drop for MessageWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread and is destroyed once.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

pub fn pump() -> bool {
    let mut msg = MSG::default();
    // SAFETY: msg is a valid out pointer for the whole loop iteration.
    unsafe {
        if GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
            return false;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    true
}

pub fn next_event() -> Option<Event> {
    EVENTS.with_borrow_mut(|events| events.pop_front())
}

pub fn quit() {
    // SAFETY: posts WM_QUIT to the calling thread's queue.
    unsafe { PostQuitMessage(0) }
}

fn find_window(class: Option<&str>, title: Option<&str>) -> Option<HWND> {
    let class = class.map(HSTRING::from);
    let title = title.map(HSTRING::from);
    let ptr = |s: &Option<HSTRING>| s.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr()));
    // SAFETY: both strings outlive the call, null pointers are allowed.
    unsafe { FindWindowW(ptr(&class), ptr(&title)) }.ok()
}

pub fn window_exists(class: &str) -> bool {
    find_window(Some(class), None).is_some()
}

pub fn post_message(class: &str, message: Message) -> bool {
    let Some(hwnd) = find_window(Some(class), None) else {
        return false;
    };
    let id = register(message.name());
    // SAFETY: posting a registered message without pointers in its parameters.
    unsafe { PostMessageW(Some(hwnd), id, WPARAM(0), LPARAM(0)) }.is_ok()
}

pub fn focus_window(title: &str) -> bool {
    let Some(hwnd) = find_window(None, Some(title)) else {
        return false;
    };
    // SAFETY: hwnd was just found, the calls fail harmlessly if it is gone.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd).as_bool()
    }
}
