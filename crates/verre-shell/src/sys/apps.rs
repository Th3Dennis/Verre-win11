use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;

use windows::core::{w, Interface, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, VK_LWIN, VK_MENU};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, IShellLinkW, SHCreateItemFromParsingName, ShellExecuteExW,
    ShellLink, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, EnumWindows, FindWindowExW, GetAncestor, GetClassNameW, GetDesktopWindow,
    GetForegroundWindow, GetIconInfo, GetTopWindow, GetWindow, GetWindowLongW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, LoadIconW, PostMessageW,
    PrivateExtractIconsW, SetForegroundWindow, ShowWindowAsync, CHILDID_SELF, EVENT_OBJECT_CLOAKED,
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_UNCLOAKED,
    GA_PARENT, GA_ROOTOWNER, GWL_EXSTYLE, GW_HWNDNEXT, GW_OWNER, HICON, ICONINFO, IDI_APPLICATION,
    OBJID_WINDOW, SW_MINIMIZE, SW_RESTORE, SW_SHOWNORMAL, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_CLOSE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use verre_core::shortcut;

use super::system::{file_description, key, process_path, read_wide};
use super::window::notify_windows_changed;
use crate::widgets::Frame;

const IGNORED_CLASSES: [&str; 5] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppWindow {
    pub hwnd: HWND,
    pub path: PathBuf,
    pub title: String,
    pub minimized: bool,
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam is the Vec passed by top_level_windows for the duration of EnumWindows.
    let windows = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
    windows.push(hwnd);
    true.into()
}

fn top_level_windows() -> Vec<HWND> {
    let mut windows = Vec::new();
    // SAFETY: the callback only pushes into the Vec, which outlives the call.
    let _ = unsafe {
        EnumWindows(
            Some(collect),
            LPARAM(&mut windows as *mut Vec<HWND> as isize),
        )
    };
    windows
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: pid is a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: cloaked is a u32 as DWMWA_CLOAKED expects.
    let result = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            size_of::<u32>() as u32,
        )
    };
    result.is_ok() && cloaked != 0
}

fn is_app_window(hwnd: HWND, own_pid: u32) -> bool {
    // SAFETY: plain queries on a window that may vanish, failures read as false.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || GetWindow(hwnd, GW_OWNER).is_ok() {
            return false;
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let app = ex & WS_EX_APPWINDOW.0 != 0;
        if !app && ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0 {
            return false;
        }
    }
    window_pid(hwnd) != own_pid && !is_cloaked(hwnd)
}

// UWP windows belong to ApplicationFrameHost, the app itself owns the hosted CoreWindow
fn hosted_app_path(hwnd: HWND) -> Option<PathBuf> {
    // SAFETY: the class name is a static wide string.
    let core = unsafe {
        FindWindowExW(
            Some(hwnd),
            None,
            w!("Windows.UI.Core.CoreWindow"),
            PCWSTR::null(),
        )
    }
    .ok()?;
    process_path(window_pid(core))
}

#[derive(Default)]
pub struct WindowTracker {
    paths: HashMap<isize, PathBuf>,
}

impl WindowTracker {
    // Ordered by z order, the most recently active window first
    pub fn app_windows(&mut self) -> Vec<AppWindow> {
        let own_pid = std::process::id();
        let mut seen = HashMap::new();
        let windows = top_level_windows()
            .into_iter()
            .filter(|hwnd| is_app_window(*hwnd, own_pid))
            .filter_map(|hwnd| {
                // SAFETY: buffers are valid, the window may vanish which yields empty strings.
                let (class, title) = unsafe {
                    (
                        read_wide(|buf| GetClassNameW(hwnd, buf)),
                        read_wide(|buf| GetWindowTextW(hwnd, buf)),
                    )
                };
                if title.is_empty() || IGNORED_CLASSES.contains(&class.as_str()) {
                    return None;
                }
                let path = match self.paths.get(&(hwnd.0 as isize)) {
                    Some(path) => path.clone(),
                    None => {
                        let hosted = (class == "ApplicationFrameWindow")
                            .then(|| hosted_app_path(hwnd))
                            .flatten();
                        let path = hosted.clone().or_else(|| process_path(window_pid(hwnd)))?;
                        // A suspended UWP app has no CoreWindow yet, so only cache resolved paths
                        if hosted.is_some() || class != "ApplicationFrameWindow" {
                            self.paths.insert(hwnd.0 as isize, path.clone());
                        }
                        path
                    }
                };
                seen.insert(hwnd.0 as isize, ());
                Some(AppWindow {
                    hwnd,
                    path,
                    title,
                    // SAFETY: plain query on a window handle.
                    minimized: unsafe { IsIconic(hwnd) }.as_bool(),
                })
            })
            .collect();
        self.paths.retain(|hwnd, _| seen.contains_key(hwnd));
        windows
    }
}

pub fn foreground_root() -> Option<HWND> {
    // SAFETY: plain queries, a vanished window yields a null handle.
    unsafe {
        let hwnd = GetForegroundWindow();
        let root = GetAncestor(hwnd, GA_ROOTOWNER);
        let root = if root.is_invalid() { hwnd } else { root };
        (!root.is_invalid()).then_some(root)
    }
}

pub fn activate_window(hwnd: HWND) {
    // SAFETY: the window may belong to another process, all calls fail harmlessly if it is gone.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd).as_bool() {
            return;
        }
        // A synthetic Alt press lifts the foreground lock for the next SetForegroundWindow
        SendInput(
            &[key(VK_MENU, false), key(VK_MENU, true)],
            size_of::<INPUT>() as i32,
        );
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn is_minimized(hwnd: HWND) -> bool {
    // SAFETY: plain query, false for a vanished window.
    unsafe { IsIconic(hwnd) }.as_bool()
}

pub fn minimize_window(hwnd: HWND) {
    // SAFETY: asynchronous so a hung app cannot block the shell.
    let _ = unsafe { ShowWindowAsync(hwnd, SW_MINIMIZE) };
}

pub fn close_window(hwnd: HWND) {
    // SAFETY: WM_CLOSE carries no pointers.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

pub fn open_start() {
    // SAFETY: a valid slice of keyboard INPUT structs.
    unsafe {
        SendInput(
            &[key(VK_LWIN, false), key(VK_LWIN, true)],
            size_of::<INPUT>() as i32,
        )
    };
}

// Runs on its own thread, starting an app can block and would freeze the dock
pub fn launch(path: &Path, args: Option<&str>) {
    let path = path.to_owned();
    let args = args.map(HSTRING::from);
    thread::spawn(move || {
        super::init_com();
        let file = HSTRING::from(path.as_os_str());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC,
            lpVerb: w!("open"),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        // SAFETY: all strings outlive the call, COM is initialised on this thread and released after it.
        unsafe {
            if let Err(e) = ShellExecuteExW(&mut info) {
                log::error!("failed to launch {}: {e}", path.display());
            }
            CoUninitialize();
        }
    });
}

fn read_shortcut(path: &Path) -> Option<shortcut::Shortcut> {
    shortcut::parse(&std::fs::read(path).ok()?)
}

fn expanded(path: &str) -> PathBuf {
    PathBuf::from(crate::dock::expand_env(path))
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

pub fn shortcut_target(path: &Path) -> Option<PathBuf> {
    let parsed = read_shortcut(path)
        .and_then(|link| link.target.clone().or_else(|| explorer_target(&link)))
        .map(|t| expanded(&t))
        .filter(|t| t.exists());
    parsed.or_else(|| com_shortcut_target(path))
}

// The File Explorer pin only names a shell folder. COM finds no path for it either, but loads the shell DLLs trying
fn explorer_target(link: &shortcut::Shortcut) -> Option<String> {
    let icon = link.icon.as_ref().filter(|_| link.icon_index == 0)?;
    icon.to_ascii_lowercase()
        .ends_with(r"\explorer.exe")
        .then(|| icon.clone())
}

fn com_shortcut_target(path: &Path) -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    // SAFETY: COM is initialised on this thread, buf outlives GetPath.
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>()
            .ok()?
            .Load(&HSTRING::from(path.as_os_str()), STGM_READ)
            .ok()?;
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
    }
    let len = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    (len > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len])))
}

#[derive(Clone, PartialEq)]
pub struct Icon {
    pub bgra: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

impl Icon {
    // Averages all pixels, drawing a large icon small would skip some of them
    pub fn shrunk(&self, size: u32) -> Self {
        let longest = self.width.max(self.height);
        if longest <= size {
            return self.clone();
        }
        let scaled = |side: u32| (side * size / longest).max(1);
        let (width, height) = (scaled(self.width), scaled(self.height));
        let turned = shrink_and_turn(&self.bgra, self.width as usize, width as usize);
        Self {
            bgra: shrink_and_turn(&turned, self.height as usize, height as usize),
            width,
            height,
        }
    }
}

// Shrinks each row to the new width and swaps rows and columns, so a second call does the other direction
fn shrink_and_turn(bgra: &[u8], width: usize, to: usize) -> Vec<u8> {
    let height = bgra.len() / 4 / width;
    let step = width as f32 / to as f32;
    let mut out = vec![0; to * height * 4];
    for (y, row) in bgra.chunks_exact(width * 4).enumerate() {
        for x in 0..to {
            let (start, end) = (x as f32 * step, (x + 1) as f32 * step);
            let mut sum = [0.0; 4];
            let covered = start as usize..(end.ceil() as usize).min(width);
            for from in covered {
                let share = end.min(from as f32 + 1.0) - start.max(from as f32);
                for (total, value) in sum.iter_mut().zip(&row[from * 4..]) {
                    *total += share * f32::from(*value);
                }
            }
            let at = (x * height + y) * 4;
            for (value, total) in out[at..at + 4].iter_mut().zip(sum) {
                *value = (total / step).round() as u8;
            }
        }
    }
    out
}

// Shell images come premultiplied, but some icons are not, and old ones have no alpha at all
fn fix_alpha(bgra: &mut [u8]) {
    let pixels = bgra.as_chunks_mut::<4>().0;
    if pixels.iter().all(|p| p[3] == 0) {
        pixels.iter_mut().for_each(|p| p[3] = 255);
    } else if pixels.iter().any(|p| p[0].max(p[1]).max(p[2]) > p[3]) {
        for p in pixels {
            let a = u16::from(p[3]);
            for c in &mut p[..3] {
                *c = (u16::from(*c) * a / 255) as u8;
            }
        }
    }
}

// Copies a bitmap into top down BGRA and deletes it
fn bitmap_pixels(bitmap: HBITMAP) -> Option<Icon> {
    // SAFETY: the bitmap is owned by the caller and deleted here, the DC is released before returning.
    unsafe {
        let mut info = BITMAP::default();
        GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some(&mut info as *mut BITMAP as *mut _),
        );
        let (width, height) = (info.bmWidth, info.bmHeight.abs());
        let mut header = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (width.max(0) * height * 4) as usize];
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut header,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        if rows != height || width <= 0 {
            return None;
        }
        fix_alpha(&mut bgra);
        Some(Icon {
            bgra,
            width: width as u32,
            height: height as u32,
        })
    }
}

// The icon belongs to the caller and is left alone, only its bitmaps are copied
pub fn icon_pixels(icon: HICON) -> Option<Icon> {
    let mut info = ICONINFO::default();
    // SAFETY: GetIconInfo hands out copies of the bitmaps, which are released here or by bitmap_pixels.
    unsafe {
        GetIconInfo(icon, &mut info).ok()?;
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask.into());
        }
        if info.hbmColor.is_invalid() {
            return None;
        }
        bitmap_pixels(info.hbmColor)
    }
}

// Windows takes the closest size and enlarges a smaller one, so ask for the largest and shrink it
const LARGEST_ICON: u32 = 256;

// Reads the icon straight from the exe resources, which keeps the heavy shell namespace DLLs out of the process
fn exe_icon(path: &Path, index: i32, size: u32) -> Option<Icon> {
    let mut name = [0u16; 260];
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.len() >= name.len() {
        return None;
    }
    name[..wide.len()].copy_from_slice(&wide);
    let mut icons = [HICON::default()];
    // SAFETY: name is null terminated, the icon and its bitmaps are released before returning.
    unsafe {
        let count = PrivateExtractIconsW(
            &name,
            index,
            LARGEST_ICON as i32,
            LARGEST_ICON as i32,
            Some(&mut icons),
            None,
            0,
        );
        if count == 0 || count == u32::MAX || icons[0].is_invalid() {
            return None;
        }
        let mut info = ICONINFO::default();
        let result = GetIconInfo(icons[0], &mut info);
        let _ = DestroyIcon(icons[0]);
        result.ok()?;
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(info.hbmMask.into());
        }
        bitmap_pixels(info.hbmColor).map(|icon| icon.shrunk(size))
    }
}

// Loads about 8 MB of shell DLLs that never leave the process again, so only the `verre --icon` helper calls this
pub fn shell_icon(path: &Path, size: u32) -> Option<Icon> {
    let size = size as i32;
    // SAFETY: COM is initialised on this thread, the returned bitmap is consumed by bitmap_pixels.
    unsafe {
        let item: IShellItem =
            SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None).ok()?;
        let factory: IShellItemImageFactory = item.cast().ok()?;
        let bitmap = factory
            .GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY)
            .ok()?;
        bitmap_pixels(bitmap)
    }
}

// Store apps and a few others carry no icon in their exe, Windows has to be asked for those
fn helper_icon(path: &Path, size: u32) -> Option<Icon> {
    let out = Command::new(std::env::current_exe().ok()?)
        .arg("--icon")
        .arg(path)
        .arg(size.to_string())
        .output()
        .inspect_err(|e| log::warn!("icon helper did not start: {e}"))
        .ok()?;
    let frame = Frame::decode(&out.stdout)?;
    Some(Icon {
        bgra: frame.pixels,
        width: frame.width,
        height: frame.height,
    })
}

// Icons of shortcuts come from their target or icon file when that is an exe, dll or ico, as the shell would show
fn shortcut_icon(path: &Path, size: u32) -> Option<Icon> {
    let link = read_shortcut(path)?;
    let (file, index) = match (&link.icon, &link.target) {
        (Some(icon), _) => (expanded(icon), link.icon_index),
        (None, Some(target)) => (expanded(target), 0),
        (None, None) => return None,
    };
    has_extension(&file, &["exe", "dll", "ico"])
        .then(|| exe_icon(&file, index, size))
        .flatten()
}

pub fn icon(path: &Path, size: u32) -> Option<Icon> {
    let own = if has_extension(path, &["exe"]) {
        exe_icon(path, 0, size)
    } else if has_extension(path, &["lnk"]) {
        shortcut_icon(path, size)
    } else {
        None
    };
    own.or_else(|| helper_icon(path, size))
}

pub fn app_path(hwnd: HWND) -> Option<PathBuf> {
    process_path(window_pid(hwnd))
}

// The description in the exe of the app a window belongs to, or its file name
pub fn app_name(hwnd: HWND) -> Option<String> {
    let path = app_path(hwnd)?;
    file_description(&path).or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))
}

// The icon of the app a window belongs to, or the generic Windows app icon
pub fn app_icon(hwnd: HWND, size: u32) -> Option<Icon> {
    app_path(hwnd)
        .and_then(|path| icon(&path, size))
        .or_else(|| {
            // SAFETY: loads a shared system icon that must not be destroyed.
            let generic = unsafe { LoadIconW(None, IDI_APPLICATION) }.ok()?;
            icon_pixels(generic)
        })
}

// Without the invisible borders, those of a maximised window reach onto the next display
fn visible_bounds(hwnd: HWND, bounds: &mut RECT) -> bool {
    // SAFETY: bounds is a valid RECT as DWMWA_EXTENDED_FRAME_BOUNDS expects.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            bounds as *mut RECT as *mut _,
            size_of::<RECT>() as u32,
        )
        .or_else(|_| GetWindowRect(hwnd, bounds))
        .is_ok()
    }
}

// Whether a visible window of another app overlaps rect, the desktop, shell windows and invisible overlays do not count
pub fn window_under(rect: RECT) -> bool {
    let own = std::process::id();
    // SAFETY: walks the top level z order, queries on vanished windows fail harmlessly.
    unsafe {
        let mut hwnd = GetTopWindow(None).ok();
        while let Some(current) = hwnd {
            let mut pid = 0;
            GetWindowThreadProcessId(current, Some(&mut pid));
            let mut bounds = RECT::default();
            let candidate = pid != own
                && IsWindowVisible(current).as_bool()
                && !IsIconic(current).as_bool()
                && !is_cloaked(current)
                && GetWindowLongW(current, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
                && visible_bounds(current, &mut bounds);
            if candidate
                && bounds.left < rect.right
                && bounds.right > rect.left
                && bounds.top < rect.bottom
                && bounds.bottom > rect.top
            {
                let class = read_wide(|buf| GetClassNameW(current, buf));
                if !IGNORED_CLASSES.contains(&class.as_str()) {
                    return true;
                }
            }
            hwnd = GetWindow(current, GW_HWNDNEXT).ok();
        }
    }
    false
}

unsafe extern "system" fn windows_callback(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    if object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 {
        return;
    }
    // A destroyed window can no longer be asked for its parent
    // SAFETY: plain queries on a window handle that may be gone.
    let top_level = event == EVENT_OBJECT_DESTROY
        || unsafe { GetAncestor(hwnd, GA_PARENT) == GetDesktopWindow() };
    if top_level {
        notify_windows_changed();
    }
}

pub struct WindowHooks(Vec<HWINEVENTHOOK>);

impl WindowHooks {
    pub fn install() -> Self {
        let ranges = [
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ];
        Self(
            ranges
                .into_iter()
                .map(|(min, max)| {
                    // SAFETY: out of context hooks delivered on this thread's message loop.
                    unsafe {
                        SetWinEventHook(
                            min,
                            max,
                            None,
                            Some(windows_callback),
                            0,
                            0,
                            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                        )
                    }
                })
                .collect(),
        )
    }
}

impl Drop for WindowHooks {
    fn drop(&mut self) {
        for hook in &self.0 {
            // SAFETY: removes a hook installed in install.
            let _ = unsafe { UnhookWinEvent(*hook) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shrinking_averages_all_pixels() {
        let icon = |bgra: Vec<u8>, width, height| Icon {
            bgra,
            width,
            height,
        };
        let row = |a: u8, b: u8| [[a; 4], [a; 4], [b; 4], [b; 4]].concat();
        let four = icon([row(0, 200), row(100, 40)].concat(), 4, 2).shrunk(2);
        assert_eq!((four.width, four.height), (2, 1));
        assert_eq!(four.bgra, [[50; 4], [120; 4]].concat());

        let plain = icon(vec![90; 256 * 256 * 4], 256, 256).shrunk(72);
        assert_eq!((plain.width, plain.height), (72, 72));
        assert!(plain.bgra.iter().all(|v| *v == 90));
        assert_eq!(plain.shrunk(100).width, 72);
    }

    #[test]
    fn shrinking_keeps_the_orientation() {
        let mut bgra = vec![0; 3 * 3 * 4];
        bgra[4 * 2..4 * 3].fill(255);
        let icon = Icon {
            bgra,
            width: 3,
            height: 3,
        };
        let small = icon.shrunk(2).bgra;
        assert!(small[4] > small[0] && small[4] > small[8] && small[4] > small[12]);
    }

    #[test]
    fn fix_alpha_handles_opaque_and_straight_alpha() {
        let mut opaque = vec![10, 20, 30, 0, 40, 50, 60, 0];
        fix_alpha(&mut opaque);
        assert_eq!(opaque, vec![10, 20, 30, 255, 40, 50, 60, 255]);

        let mut straight = vec![200, 100, 50, 128];
        fix_alpha(&mut straight);
        assert_eq!(straight, vec![100, 50, 25, 128]);

        let mut premultiplied = vec![100, 50, 25, 128];
        fix_alpha(&mut premultiplied);
        assert_eq!(premultiplied, vec![100, 50, 25, 128]);
    }

    #[test]
    fn explorer_pin_resolves_without_com() {
        let mut link = shortcut::Shortcut {
            target: None,
            icon: Some(r"%windir%\explorer.exe".into()),
            icon_index: 0,
        };
        assert_eq!(explorer_target(&link), link.icon);
        link.icon_index = 5;
        assert_eq!(explorer_target(&link), None);
        link.icon = Some(r"C:\Apps\zed.exe".into());
        link.icon_index = 0;
        assert_eq!(explorer_target(&link), None);
    }
}
