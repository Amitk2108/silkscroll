//! Finds out which app a wheel event is aimed at, and whether we may touch it.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromRect, MonitorFromWindow,
};
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GA_ROOT, GUITHREADINFO, GW_OWNER, GWL_EXSTYLE, GWL_STYLE, GetAncestor, GetClassNameW,
    GetClientRect, GetClipCursor, GetDesktopWindow, GetForegroundWindow, GetGUIThreadInfo, GetShellWindow,
    GetSystemMetrics, GetWindow, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowThreadProcessId,
    IsWindowVisible, IsZoomed, MOUSEWHEEL_ROUTING_MOUSE_POS, RealGetWindowClassW, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETMOUSEWHEELROUTING, SystemParametersInfoW,
    WS_CAPTION, WS_EX_TOOLWINDOW, WindowFromPoint,
};

use crate::win::{exe_path, wide};

pub struct AppInfo {
    /// Lowercase file name such as `chrome.exe`; empty if unknown.
    pub exe: String,
    /// False when Windows would silently drop the scroll events we inject,
    /// which happens for apps running as administrator while we are not.
    pub can_inject: bool,
    /// Installed where game stores put games.
    pub is_game: bool,
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

fn open_process(pid: u32) -> Option<ProcessHandle> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!handle.is_null()).then_some(ProcessHandle(handle))
}

fn image_path(process: HANDLE) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) };
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

fn token_elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let token = ProcessHandle(token);
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut returned = 0;
        let ok = GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        (ok != 0).then_some(elevation.TokenIsElevated != 0)
    }
}

pub fn self_elevated() -> bool {
    static ELEVATED: OnceLock<bool> = OnceLock::new();
    *ELEVATED.get_or_init(|| token_elevated(unsafe { GetCurrentProcess() }).unwrap_or(false))
}

pub fn exe_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_ascii_lowercase()
}

fn own_exe() -> &'static str {
    static OWN: OnceLock<String> = OnceLock::new();
    OWN.get_or_init(|| exe_name(&exe_path().to_string_lossy()))
}

pub fn process_path(pid: u32) -> Option<String> {
    open_process(pid).and_then(|p| image_path(p.0))
}

/// Folders game stores install games into.
fn looks_like_game(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    path.contains(r"\steamapps\common\") || path.contains(r"\xboxgames\")
}

pub fn app_info(pid: u32) -> AppInfo {
    let Some(process) = open_process(pid) else {
        return AppInfo { exe: String::new(), can_inject: self_elevated(), is_game: false };
    };
    let path = image_path(process.0);
    let exe = path.as_deref().map(exe_name).unwrap_or_default();
    let is_game = path.as_deref().is_some_and(looks_like_game);
    let can_inject = self_elevated() || token_elevated(process.0) == Some(false);
    AppInfo { exe, can_inject, is_game }
}

pub fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

/// The process of the app that owns the top-level window `root`. Store apps
/// draw inside a frame window that belongs to ApplicationFrameHost.exe; their
/// own process owns the frame's CoreWindow child.
pub fn app_pid(root: HWND) -> u32 {
    if class_name(root) == "ApplicationFrameWindow" {
        let core = unsafe {
            FindWindowExW(root, std::ptr::null_mut(), wide("Windows.UI.Core.CoreWindow").as_ptr(), std::ptr::null())
        };
        if !core.is_null() {
            return pid_of(core);
        }
    }
    pid_of(root)
}

/// The window a wheel event goes to, and its top-level window.
pub struct WheelTarget {
    pub leaf: HWND,
    pub root: HWND,
}

/// Windows sends the wheel to the window under the pointer when *Scroll
/// inactive windows when I hover over them* is on (the default), otherwise to
/// the window with keyboard focus.
fn wheel_follows_pointer() -> bool {
    let mut routing = MOUSEWHEEL_ROUTING_MOUSE_POS;
    let ok = unsafe { SystemParametersInfoW(SPI_GETMOUSEWHEELROUTING, 0, (&mut routing as *mut u32).cast(), 0) };
    ok == 0 || routing == MOUSEWHEEL_ROUTING_MOUSE_POS
}

fn focus_window() -> HWND {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.is_null() {
            return foreground;
        }
        let mut info = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let thread = GetWindowThreadProcessId(foreground, std::ptr::null_mut());
        if GetGUIThreadInfo(thread, &mut info) != 0 && !info.hwndFocus.is_null() { info.hwndFocus } else { foreground }
    }
}

/// Where a wheel event at screen point `pt` will be delivered.
pub fn wheel_target(pt: POINT) -> Option<WheelTarget> {
    let leaf = if wheel_follows_pointer() { unsafe { WindowFromPoint(pt) } } else { focus_window() };
    if leaf.is_null() {
        return None;
    }
    let root = unsafe { GetAncestor(leaf, GA_ROOT) };
    Some(WheelTarget { leaf, root: if root.is_null() { leaf } else { root } })
}

fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..len.max(0) as usize])
}

/// The standard control a window is built on, such as `Edit` for a WinForms or
/// Delphi text box whose own class name is something else.
fn real_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { RealGetWindowClassW(hwnd, buf.as_mut_ptr(), buf.len() as u32) };
    String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())])
}

/// Controls that scroll whole lines or steps per wheel message, or animate the
/// wheel themselves. Small smoothed events only make them scroll later and
/// choppier (a text box waits for a whole notch, then jumps the same lines) or
/// count every event as a step (spin boxes, sliders, menus).
fn step_control_class(class: &str) -> bool {
    let class = class.to_ascii_lowercase();
    // WinForms names its controls `WindowsForms10.<control>.app.<id>`.
    let class = class.strip_prefix("windowsforms10.").and_then(|s| s.split('.').next()).unwrap_or(&class);
    matches!(
        class,
        "edit"
            | "listbox"
            | "combobox"
            | "combolbox"
            | "msctls_updown32"
            | "msctls_trackbar32"
            | "#32768"
            | "scintilla"
    ) || class.contains("richedit")
}

/// The wheel goes to a control that scrolls in fixed steps (see
/// [`step_control_class`]). Never worth smoothing, whatever the app.
pub fn step_control(target: &WheelTarget) -> bool {
    step_control_class(&real_class_name(target.leaf)) || step_control_class(&class_name(target.leaf))
}

/// The wheel goes to WPF content, which moves a fixed 48 px for every wheel
/// message, so dozens of small events would scroll it far too far. Checks the
/// window that gets the wheel, so WPF hosted inside another app counts too.
pub fn wpf(target: &WheelTarget) -> bool {
    class_name(target.leaf).starts_with("HwndWrapper[")
}

/// The pointer is confined to the inside of `root`, which games do while you
/// play. A pointer kept on one whole monitor is a cursor-lock tool, not a game.
pub fn cursor_captured(root: HWND) -> bool {
    unsafe {
        let mut clip = RECT::default();
        if GetClipCursor(&mut clip) == 0 {
            return false;
        }
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let confined = clip.left > x || clip.top > y || clip.right < x + w || clip.bottom < y + h;
        let mut client = RECT::default();
        if !confined || GetClientRect(root, &mut client) == 0 {
            return false;
        }
        let mut monitor = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let m = MonitorFromRect(&clip, MONITOR_DEFAULTTONULL);
        if !m.is_null() && GetMonitorInfoW(m, &mut monitor) != 0 {
            let r = monitor.rcMonitor;
            if (clip.left, clip.top, clip.right, clip.bottom) == (r.left, r.top, r.right, r.bottom) {
                return false;
            }
        }
        let mut top_left = POINT { x: client.left, y: client.top };
        let mut bottom_right = POINT { x: client.right, y: client.bottom };
        ClientToScreen(root, &mut top_left);
        ClientToScreen(root, &mut bottom_right);
        clip.left >= top_left.x
            && clip.top >= top_left.y
            && clip.right <= bottom_right.x
            && clip.bottom <= bottom_right.y
    }
}

/// A borderless window covering its whole monitor: almost always a game or
/// a video player rather than a document you'd scroll through. Browsers in
/// fullscreen (F11) are still documents.
pub fn is_fullscreen(hwnd: HWND) -> bool {
    unsafe {
        if hwnd == GetShellWindow() || hwnd == GetDesktopWindow() || IsZoomed(hwnd) != 0 {
            return false;
        }
        if matches!(class_name(hwnd).as_str(), "WorkerW" | "Progman" | "Chrome_WidgetWin_1" | "MozillaWindowClass") {
            return false;
        }
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        if style & WS_CAPTION == WS_CAPTION {
            return false;
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        if monitor.is_null() {
            return false;
        }
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return false;
        }
        let m = info.rcMonitor;
        rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
    }
}

/// The app the user is working in, as `(exe, full path)`, ignoring the
/// taskbar, desktop, menus and SilkScroll itself. The tray menu uses it for
/// "Disable for <app>".
pub fn foreground_app() -> Option<(String, String)> {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let class = class_name(hwnd);
    if matches!(
        class.as_str(),
        "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "Progman"
            | "WorkerW"
            | "#32768"
    ) {
        return None;
    }
    let path = process_path(app_pid(hwnd))?;
    let exe = exe_name(&path);
    (exe != own_exe()).then_some((exe, path))
}

/// Apps with a visible window right now, as `(exe, full path)`, sorted.
pub fn running_apps() -> Vec<(String, String)> {
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> i32 {
        let windows = unsafe { &mut *(lparam as *mut Vec<HWND>) };
        windows.push(hwnd);
        1
    }
    let mut windows: Vec<HWND> = Vec::new();
    unsafe { EnumWindows(Some(collect), &mut windows as *mut Vec<HWND> as LPARAM) };

    let mut apps: Vec<(String, String)> = Vec::new();
    for hwnd in windows {
        unsafe {
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            if IsWindowVisible(hwnd) == 0
                || GetWindowTextLengthW(hwnd) == 0
                || !GetWindow(hwnd, GW_OWNER).is_null()
                || ex_style & WS_EX_TOOLWINDOW != 0
            {
                continue;
            }
        }
        let Some(path) = process_path(app_pid(hwnd)) else { continue };
        let exe = exe_name(&path);
        if exe != own_exe() && !apps.iter().any(|(e, _)| *e == exe) {
            apps.push((exe, path));
        }
    }
    apps.sort();
    apps
}

/// Remembers process lookups for a few seconds; the mouse hook runs for every
/// wheel event and must stay fast.
#[derive(Default)]
pub struct AppCache {
    entries: HashMap<u32, (Rc<AppInfo>, Instant)>,
}

impl AppCache {
    const TTL: Duration = Duration::from_secs(5);

    pub fn get(&mut self, pid: u32) -> Rc<AppInfo> {
        let now = Instant::now();
        if let Some((info, at)) = self.entries.get(&pid) {
            if now.duration_since(*at) < Self::TTL {
                return info.clone();
            }
        }
        if self.entries.len() > 256 {
            self.entries.clear();
        }
        let info = Rc::new(app_info(pid));
        self.entries.insert(pid, (info.clone(), now));
        info
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_that_step_per_message_are_recognized() {
        for class in [
            "Edit",
            "ListBox",
            "ComboBox",
            "WindowsForms10.COMBOBOX.app.0.2a8a2a0_r3_ad1",
            "ComboLBox",
            "msctls_updown32",
            "msctls_trackbar32",
            "#32768",
            "RICHEDIT50W",
            "RichEditD2DPT",
            "WindowsForms10.RichEdit20W.app.0.18ce3ae_r8_ad1",
            "WindowsForms10.Edit.app.0.2a8a2a0_r3_ad1",
            "WindowsForms10.ListBox.app.0.2a8a2a0_r3_ad1",
            "WindowsForms10.msctls_trackbar32.app.0.2a8a2a0_r3_ad1",
            "Scintilla",
        ] {
            assert!(step_control_class(class), "{class}");
        }
        for class in [
            "Chrome_RenderWidgetHostHWND",
            "DirectUIHWND",
            "SysListView32",
            "EXCEL7",
            "MozillaWindowClass",
            "Editor",
            "HwndWrapper[App;;1f2e]",
            "WindowsForms10.Window.8.app.0.2a8a2a0_r3_ad1",
        ] {
            assert!(!step_control_class(class), "{class}");
        }
    }

    #[test]
    fn games_are_recognized_by_where_they_are_installed() {
        assert!(looks_like_game(r"D:\SteamLibrary\steamapps\common\Portal 2\portal2.exe"));
        assert!(looks_like_game(r"C:\XboxGames\Forza\Content\forza.exe"));
        assert!(!looks_like_game(r"C:\Program Files (x86)\Steam\steam.exe"));
        assert!(!looks_like_game(r"C:\Program Files\Google\Chrome\Application\chrome.exe"));
    }
}
