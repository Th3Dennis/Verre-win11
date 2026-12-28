use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;

use verre_core::ipc::Message;
use windows::core::{Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{ERROR_CLASS_ALREADY_EXISTS, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::POWERBROADCAST_SETTING;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{
    GetDpiForWindow, GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
    VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::NIN_SELECT;
use windows::Win32::UI::WindowsAndMessaging::MSGFLT_ALLOW;
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    FindWindowW, GetMessageW, IsIconic, KillTimer, LoadCursorW, PostMessageW, PostQuitMessage,
    PostThreadMessageW, RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, SetTimer,
    ShowWindow, TranslateMessage, HTCLIENT, IDC_ARROW, MA_NOACTIVATE, MSG, PBT_POWERSETTINGCHANGE,
    SM_CXSMICON, SW_HIDE, SW_RESTORE, SW_SHOW, WA_INACTIVE, WINDOW_EX_STYLE, WM_ACTIVATE, WM_APP,
    WM_CAPTURECHANGED, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION,
    WM_HOTKEY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_NCCALCSIZE, WM_NCHITTEST, WM_NULL, WM_PAINT, WM_POWERBROADCAST, WM_RBUTTONUP,
    WM_SETTINGCHANGE, WM_TIMECHANGE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, GetWindowRect, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, HTCAPTION,
    HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, WINDOWPOS,
    WM_EXITSIZEMOVE, WM_MOUSEWHEEL, WM_NCRBUTTONUP, WM_WINDOWPOSCHANGING, WS_EX_TRANSPARENT,
};

use super::{Battery, MouseBattery};

pub const TRAY_CALLBACK: u32 = WM_APP + 1;
pub const TRAY_ICON_ID: usize = 1;
pub const APPBAR_CALLBACK: u32 = WM_APP + 2;
const NETWORK_CHANGED: u32 = WM_APP + 3;
const VOLUME_CHANGED: u32 = WM_APP + 4;
const AUDIO_DEVICE_CHANGED: u32 = WM_APP + 5;
const FOREGROUND_CHANGED: u32 = WM_APP + 6;
const TASKBAR_SHOWN: u32 = WM_APP + 7;
const WINDOWS_CHANGED: u32 = WM_APP + 8;
const CONTROLS_CHANGED: u32 = WM_APP + 9;
const WIDGETS_READY: u32 = WM_APP + 10;
const MOUSE_BATTERY: u32 = WM_APP + 11;
const FRAME: u32 = WM_APP + 12;
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
const MK_CONTROL_FLAG: usize = 0x8;
pub const CLOCK_TIMER: usize = 1;
pub const BAR_HIDE_TIMER: usize = 2;
pub const BAR_REVEAL_TIMER: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    Move { x: i32, y: i32 },
    Leave,
    Down { x: i32, y: i32 },
    Up { x: i32, y: i32 },
    Menu { x: i32, y: i32 },
    CaptureLost,
    Timer(usize),
    AppBar { notification: u32, flag: bool },
    Key(u32),
    Deactivated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Ipc(Message),
    TaskbarCreated,
    TaskbarShown,
    TrayMenu {
        x: i32,
        y: i32,
    },
    BarPaint,
    BarClick {
        bar: isize,
        x: i32,
        y: i32,
    },
    BarAppBar {
        bar: isize,
        notification: u32,
        flag: bool,
    },
    BarDpiChanged,
    BarHover(bool),
    BarHide,
    BarReveal,
    DisplayChanged,
    ThemeChanged,
    ClockTick,
    PowerChanged,
    MouseBattery(MouseBattery),
    Foreground,
    NetworkChanged,
    VolumeChanged,
    AudioDeviceChanged,
    WindowsChanged,
    ControlsChanged,
    WidgetsReady,
    WidgetTimer(usize),
    WidgetMoved(isize),
    WidgetZoom(bool),
    WidgetMenu {
        x: i32,
        y: i32,
    },
    TrayChanged,
    Hotkey(i32),
    Dock(Input),
    Panel(Input),
    TrayPanel(Input),
}

struct Registered {
    ipc: [(u32, Message); Message::ALL.len()],
    taskbar_created: u32,
}

static REGISTERED: OnceLock<Registered> = OnceLock::new();
static MAIN_WINDOW: AtomicIsize = AtomicIsize::new(0);
static WINDOWS_PENDING: AtomicBool = AtomicBool::new(false);
static SELF_BROADCAST: AtomicBool = AtomicBool::new(false);

// Our own TaskbarCreated broadcast reaches our main window too, and must not rebuild the bars
pub fn set_self_broadcast(on: bool) {
    SELF_BROADCAST.store(on, Ordering::Release);
}

thread_local! {
    static EVENTS: RefCell<VecDeque<Event>> = RefCell::default();
}

// Sent messages run inside GetMessageW without ending it, so wake the loop with a posted one
pub fn push_event(event: Event) {
    let first = EVENTS.with_borrow_mut(|events| {
        if events.contains(&event) {
            return false;
        }
        events.push_back(event);
        events.len() == 1
    });
    if first {
        // SAFETY: posts a message without parameters to the calling thread's own queue.
        let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_NULL, WPARAM(0), LPARAM(0)) };
    }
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

fn split_point(value: usize) -> (i32, i32) {
    let x = (value & 0xffff) as u16 as i16;
    let y = ((value >> 16) & 0xffff) as u16 as i16;
    (x.into(), y.into())
}

// Version 4 sends the point in wparam and id<<16|event in lparam, older hosts send id and a mouse message
fn tray_menu_point(wparam: usize, lparam: usize) -> Option<(i32, i32)> {
    let version_4 = (lparam >> 16) & 0xffff == TRAY_ICON_ID;
    match (lparam & 0xffff) as u32 {
        NIN_SELECT | NIN_KEYSELECT | WM_CONTEXTMENU if version_4 => Some(split_point(wparam)),
        WM_LBUTTONUP | WM_RBUTTONUP if !version_4 && wparam == TRAY_ICON_ID => {
            Some(super::cursor_point())
        }
        _ => None,
    }
}

fn translate_main(msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<Event> {
    match msg {
        TRAY_CALLBACK => {
            let (x, y) = tray_menu_point(wparam.0, lparam.0 as usize)?;
            Some(Event::TrayMenu { x, y })
        }
        NETWORK_CHANGED => Some(Event::NetworkChanged),
        VOLUME_CHANGED => Some(Event::VolumeChanged),
        AUDIO_DEVICE_CHANGED => Some(Event::AudioDeviceChanged),
        FOREGROUND_CHANGED => Some(Event::Foreground),
        TASKBAR_SHOWN => Some(Event::TaskbarShown),
        CONTROLS_CHANGED => Some(Event::ControlsChanged),
        WIDGETS_READY => Some(Event::WidgetsReady),
        MOUSE_BATTERY => Some(Event::MouseBattery(match wparam.0 {
            0 => MouseBattery::Missing,
            1 => MouseBattery::Asleep,
            _ => MouseBattery::Level(Battery {
                percent: lparam.0 as u8,
                charging: wparam.0 == 3,
            }),
        })),
        WM_HOTKEY => Some(Event::Hotkey(wparam.0 as i32)),
        WINDOWS_CHANGED => {
            WINDOWS_PENDING.store(false, Ordering::Release);
            Some(Event::WindowsChanged)
        }
        WM_CLOSE => Some(Event::Ipc(Message::Quit)),
        // The process may be ended right after this returns, so restore synchronously
        WM_ENDSESSION if wparam.0 != 0 => {
            super::taskbar::run_crash_handler();
            None
        }
        0 => None,
        _ => {
            let registered = registered();
            if msg == registered.taskbar_created {
                return (!SELF_BROADCAST.load(Ordering::Acquire)).then_some(Event::TaskbarCreated);
            }
            registered
                .ipc
                .iter()
                .find(|(id, _)| *id == msg)
                .map(|(_, message)| Event::Ipc(*message))
        }
    }
}

extern "system" fn main_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match translate_main(msg, wparam, lparam) {
        Some(event) => {
            push_event(event);
            LRESULT(0)
        }
        // SAFETY: forwards the unmodified message to the default handler.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn is_theme_change(lparam: LPARAM) -> bool {
    if lparam.0 == 0 {
        return false;
    }
    // SAFETY: WM_SETTINGCHANGE passes a null terminated string or null in lparam.
    let name = unsafe { PCWSTR(lparam.0 as *const u16).to_string() };
    name.is_ok_and(|n| n == "ImmersiveColorSet")
}

fn is_power_setting(lparam: LPARAM) -> bool {
    lparam.0 != 0 && {
        // SAFETY: PBT_POWERSETTINGCHANGE passes a POWERBROADCAST_SETTING in lparam.
        let setting = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
        setting.DataLength > 0
    }
}

extern "system" fn bar_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let event = match msg {
        WM_NCCALCSIZE if wparam.0 != 0 => return LRESULT(0),
        WM_NCHITTEST => return LRESULT(HTCLIENT as isize),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_PAINT => {
            // SAFETY: validating our own window, painting happens after dispatch.
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            Some(Event::BarPaint)
        }
        WM_LBUTTONUP => {
            let (x, y) = split_point(lparam.0 as usize);
            Some(Event::BarClick {
                bar: hwnd.0 as isize,
                x,
                y,
            })
        }
        APPBAR_CALLBACK => Some(Event::BarAppBar {
            bar: hwnd.0 as isize,
            notification: wparam.0 as u32,
            flag: lparam.0 != 0,
        }),
        WM_DPICHANGED => Some(Event::BarDpiChanged),
        WM_DISPLAYCHANGE => Some(Event::DisplayChanged),
        WM_SETTINGCHANGE if is_theme_change(lparam) => Some(Event::ThemeChanged),
        WM_TIMER if wparam.0 == CLOCK_TIMER => Some(Event::ClockTick),
        WM_TIMER if wparam.0 == BAR_HIDE_TIMER => Some(Event::BarHide),
        WM_TIMER if wparam.0 == BAR_REVEAL_TIMER => Some(Event::BarReveal),
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: track is a valid TRACKMOUSEEVENT for our own window.
            let _ = unsafe { TrackMouseEvent(&mut track) };
            Some(Event::BarHover(true))
        }
        WM_MOUSELEAVE => Some(Event::BarHover(false)),
        WM_TIMECHANGE => Some(Event::ClockTick),
        WM_POWERBROADCAST if wparam.0 as u32 == PBT_POWERSETTINGCHANGE => {
            is_power_setting(lparam).then_some(Event::PowerChanged)
        }
        _ => None,
    };
    if let Some(event) = event {
        push_event(event);
        if msg == WM_POWERBROADCAST {
            return LRESULT(1);
        }
        if msg != WM_SETTINGCHANGE && msg != WM_DISPLAYCHANGE && msg != WM_TIMECHANGE {
            return LRESULT(0);
        }
    }
    // SAFETY: forwards the unmodified message to the default handler.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

const DOCK: u8 = 0;
const PANEL: u8 = 1;
const TRAY_PANEL: u8 = 2;

fn surface_event<const KIND: u8>(input: Input) -> Event {
    match KIND {
        PANEL => Event::Panel(input),
        TRAY_PANEL => Event::TrayPanel(input),
        _ => Event::Dock(input),
    }
}

// Layered surfaces: the dock never takes focus, the Control Centre panel does so it can close on focus loss
extern "system" fn surface_wndproc<const KIND: u8>(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let point = || split_point(lparam.0 as usize);
    let input = match msg {
        WM_MOUSEACTIVATE if KIND == DOCK => return LRESULT(MA_NOACTIVATE as isize),
        WM_KEYDOWN => Some(Input::Key(wparam.0 as u32)),
        WM_ACTIVATE if wparam.0 & 0xffff == WA_INACTIVE as usize => Some(Input::Deactivated),
        WM_MOUSEMOVE => {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: track is a valid TRACKMOUSEEVENT for our own window.
            let _ = unsafe { TrackMouseEvent(&mut track) };
            let (x, y) = point();
            Some(Input::Move { x, y })
        }
        WM_MOUSELEAVE => Some(Input::Leave),
        WM_LBUTTONDOWN => {
            // SAFETY: captures the mouse for our own window while a button is down.
            unsafe { SetCapture(hwnd) };
            let (x, y) = point();
            Some(Input::Down { x, y })
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            push_event(surface_event::<KIND>(Input::Up { x, y }));
            // SAFETY: releases the capture taken on button down.
            let _ = unsafe { ReleaseCapture() };
            return LRESULT(0);
        }
        WM_RBUTTONUP => {
            let (x, y) = point();
            Some(Input::Menu { x, y })
        }
        WM_CAPTURECHANGED => Some(Input::CaptureLost),
        WM_TIMER | FRAME => Some(Input::Timer(wparam.0)),
        APPBAR_CALLBACK => Some(Input::AppBar {
            notification: wparam.0 as u32,
            flag: lparam.0 != 0,
        }),
        WM_DPICHANGED | WM_DISPLAYCHANGE => {
            push_event(Event::DisplayChanged);
            None
        }
        WM_SETTINGCHANGE if is_theme_change(lparam) => {
            push_event(Event::ThemeChanged);
            None
        }
        _ => None,
    };
    match input {
        Some(input) => {
            push_event(surface_event::<KIND>(input));
            LRESULT(0)
        }
        // SAFETY: forwards the unmodified message to the default handler.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// An elevated shell would otherwise never receive these messages from Explorer
fn allow_from_explorer(hwnd: HWND, msg: u32) {
    // SAFETY: changes the message filter of our own window only.
    let _ = unsafe { ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, None) };
}

type WndProc = extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

fn create(class: &str, wndproc: WndProc, ex_style: WINDOW_EX_STYLE) -> Result<HWND> {
    let class = HSTRING::from(class);
    // SAFETY: the class name outlives both calls and wndproc matches the WNDPROC signature.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            let error = Error::from_thread();
            if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(error);
            }
        }
        CreateWindowExW(
            ex_style,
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
        )
    }
}

pub struct OwnedWindow(HWND);

impl OwnedWindow {
    pub fn hwnd(&self) -> HWND {
        self.0
    }

    pub fn dpi(&self) -> u32 {
        // SAFETY: the window handle is owned by self and still alive.
        unsafe { GetDpiForWindow(self.0) }
    }

    pub fn set_timer(&self, id: usize, ms: u32) {
        // SAFETY: the timer is bound to our own window and killed on drop.
        unsafe { SetTimer(Some(self.0), id, ms, None) };
    }

    pub fn show_bottom(&self) {
        // SAFETY: positions our own window without activating it.
        let _ = unsafe {
            SetWindowPos(
                self.0,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            )
        };
    }

    pub fn hide(&self) {
        // SAFETY: the window handle is owned by self and still alive.
        let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
    }

    pub fn set_click_through(&self, on: bool) {
        // SAFETY: reads and updates the extended style of our own window.
        unsafe {
            let style = GetWindowLongPtrW(self.0, GWL_EXSTYLE);
            let transparent = WS_EX_TRANSPARENT.0 as isize;
            let next = if on {
                style | transparent
            } else {
                style & !transparent
            };
            if next != style {
                SetWindowLongPtrW(self.0, GWL_EXSTYLE, next);
            }
        }
    }

    pub fn position(&self) -> (i32, i32) {
        let mut rect = RECT::default();
        // SAFETY: rect is a valid out pointer for our own window.
        let _ = unsafe { GetWindowRect(self.0, &mut rect) };
        (rect.left, rect.top)
    }

    pub fn show(&self) {
        // SAFETY: the window handle is owned by self and still alive.
        let _ = unsafe { ShowWindow(self.0, SW_SHOW) };
    }

    pub fn kill_timer(&self, id: usize) {
        // SAFETY: killing a timer of our own window, unknown ids fail harmlessly.
        let _ = unsafe { KillTimer(Some(self.0), id) };
    }
}

impl Drop for OwnedWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread and is destroyed once.
        unsafe {
            let _ = KillTimer(Some(self.0), CLOCK_TIMER);
            let _ = DestroyWindow(self.0);
        }
    }
}

// Hidden top level window: unlike a message only window it receives TaskbarCreated and can own popup menus
pub struct MessageWindow(OwnedWindow);

impl MessageWindow {
    pub fn create(class: &str) -> Result<Self> {
        registered();
        set_dpi_aware();
        let hwnd = create(class, main_wndproc, WS_EX_TOOLWINDOW)?;
        allow_from_explorer(hwnd, registered().taskbar_created);
        allow_from_explorer(hwnd, TRAY_CALLBACK);
        MAIN_WINDOW.store(hwnd.0 as isize, Ordering::Release);
        Ok(Self(OwnedWindow(hwnd)))
    }

    pub fn hwnd(&self) -> HWND {
        self.0.hwnd()
    }

    pub fn small_icon_size(&self) -> u32 {
        // SAFETY: the window handle is owned by self and still alive.
        unsafe { GetSystemMetricsForDpi(SM_CXSMICON, self.0.dpi()) as u32 }
    }
}

impl Drop for MessageWindow {
    fn drop(&mut self) {
        MAIN_WINDOW.store(0, Ordering::Release);
    }
}

pub fn create_bar_window(class: &str) -> Result<OwnedWindow> {
    create(
        class,
        bar_wndproc,
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
    )
    .inspect(|hwnd| allow_from_explorer(*hwnd, APPBAR_CALLBACK))
    .map(OwnedWindow)
}

pub fn create_panel_window(class: &str) -> Result<OwnedWindow> {
    create(
        class,
        surface_wndproc::<PANEL>,
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
    )
    .map(OwnedWindow)
}

pub fn create_tray_panel_window(class: &str) -> Result<OwnedWindow> {
    create(
        class,
        surface_wndproc::<TRAY_PANEL>,
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
    )
    .map(OwnedWindow)
}

pub fn create_dock_window(class: &str) -> Result<OwnedWindow> {
    create(
        class,
        surface_wndproc::<DOCK>,
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
    )
    .inspect(|hwnd| allow_from_explorer(*hwnd, APPBAR_CALLBACK))
    .map(OwnedWindow)
}

pub fn post_frame(hwnd: isize, timer: usize) {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: posting a private message with plain integers, safe from any thread.
    let _ = unsafe { PostMessageW(Some(hwnd), FRAME, WPARAM(timer), LPARAM(0)) };
}

fn post_to_main(msg: u32) {
    post_values(msg, 0, 0);
}

fn post_values(msg: u32, wparam: usize, lparam: isize) {
    let hwnd = MAIN_WINDOW.load(Ordering::Acquire);
    if hwnd != 0 {
        let hwnd = HWND(hwnd as *mut _);
        // SAFETY: posting a private message with plain integers, safe from any thread.
        let _ = unsafe { PostMessageW(Some(hwnd), msg, WPARAM(wparam), LPARAM(lparam)) };
    }
}

pub fn notify_network_changed() {
    post_to_main(NETWORK_CHANGED);
}

pub fn notify_mouse_battery(state: MouseBattery) {
    let (kind, percent) = match state {
        MouseBattery::Missing => (0, 0),
        MouseBattery::Asleep => (1, 0),
        MouseBattery::Level(b) => (2 + usize::from(b.charging), isize::from(b.percent)),
    };
    post_values(MOUSE_BATTERY, kind, percent);
}

pub fn notify_volume_changed() {
    post_to_main(VOLUME_CHANGED);
}

pub fn notify_audio_device_changed() {
    post_to_main(AUDIO_DEVICE_CHANGED);
}

// WinEvent callbacks run inside GetMessageW, so a posted message is needed to wake the loop
pub fn notify_foreground_changed() {
    post_to_main(FOREGROUND_CHANGED);
}

pub fn mouse_buttons_down() -> bool {
    // SAFETY: plain key state queries.
    unsafe {
        [VK_LBUTTON, VK_RBUTTON]
            .iter()
            .any(|key| GetAsyncKeyState(key.0 as i32) < 0)
    }
}

pub fn notify_widgets_ready() {
    post_to_main(WIDGETS_READY);
}

// Widgets stay under every other window, locked ones let the mouse through to the desktop
extern "system" fn widget_wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_WINDOWPOSCHANGING => {
            // SAFETY: for this message lparam points to a WINDOWPOS owned by the caller.
            let pos = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
            pos.hwndInsertAfter = HWND_BOTTOM;
            LRESULT(0)
        }
        WM_TIMER => {
            push_event(Event::WidgetTimer(wparam.0));
            LRESULT(0)
        }
        // Dragging anywhere moves the widgets with the system move loop
        WM_NCHITTEST => LRESULT(HTCAPTION as isize),
        WM_EXITSIZEMOVE => {
            push_event(Event::WidgetMoved(hwnd.0 as isize));
            LRESULT(0)
        }
        WM_NCRBUTTONUP => {
            let (x, y) = split_point(lparam.0 as usize);
            push_event(Event::WidgetMenu { x, y });
            LRESULT(0)
        }
        WM_MOUSEWHEEL if wparam.0 & MK_CONTROL_FLAG != 0 => {
            push_event(Event::WidgetZoom(
                ((wparam.0 >> 16) & 0xffff) as u16 as i16 > 0,
            ));
            LRESULT(0)
        }
        // SAFETY: default handling for our own window.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

// Without this Windows reports 96 DPI everywhere and scales our bitmaps up blurry, or not at all for layered windows
pub fn set_dpi_aware() {
    // SAFETY: setting the awareness of our own process before any window exists.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

pub fn create_widget_window(class: &str) -> Result<OwnedWindow> {
    create(
        class,
        widget_wndproc,
        WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
    )
    .map(OwnedWindow)
}

pub fn notify_controls_changed() {
    post_to_main(CONTROLS_CHANGED);
}

pub fn notify_windows_changed() {
    if !WINDOWS_PENDING.swap(true, Ordering::AcqRel) {
        post_to_main(WINDOWS_CHANGED);
    }
}

pub fn notify_taskbar_shown() {
    post_to_main(TASKBAR_SHOWN);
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

#[cfg(test)]
mod tests {
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use windows::Win32::UI::WindowsAndMessaging::SendNotifyMessageW;

    use super::*;

    // Explorer sends the tray callback instead of posting it, and a sent message alone never ends GetMessageW
    #[test]
    fn sent_callback_wakes_the_pump() {
        let (handle, window) = mpsc::channel();
        let (done, result) = mpsc::channel();
        thread::spawn(move || {
            let window = MessageWindow::create("VerreTestPump").unwrap();
            handle.send(window.hwnd().0 as isize).unwrap();
            pump();
            done.send(next_event()).unwrap();
        });
        let hwnd = HWND(window.recv().unwrap() as *mut _);
        let lparam = LPARAM(((TRAY_ICON_ID << 16) | WM_CONTEXTMENU as usize) as isize);
        // SAFETY: sends plain integers to the test window of the other thread.
        unsafe { SendNotifyMessageW(hwnd, TRAY_CALLBACK, WPARAM(0), lparam) }.unwrap();
        let event = result.recv_timeout(Duration::from_secs(5));
        assert_eq!(event, Ok(Some(Event::TrayMenu { x: 0, y: 0 })));
    }

    #[test]
    fn tray_clicks_open_the_menu() {
        let point = (200 << 16) | 100;
        let v4 = |event: u32| tray_menu_point(point, (TRAY_ICON_ID << 16) | event as usize);
        for event in [NIN_SELECT, NIN_KEYSELECT, WM_CONTEXTMENU] {
            assert_eq!(v4(event), Some((100, 200)));
        }
        // Sent along with the events above, must not open a second menu
        for event in [WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONUP] {
            assert_eq!(v4(event), None);
        }
        let legacy = |event: u32| tray_menu_point(TRAY_ICON_ID, event as usize);
        assert!(legacy(WM_LBUTTONUP).is_some());
        assert!(legacy(WM_RBUTTONUP).is_some());
        assert!(legacy(WM_MOUSEMOVE).is_none());
    }
}
