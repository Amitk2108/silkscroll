//! The engine process's tray icon, its menu, and config reloads.
//!
//! Left-click opens the settings window. Right-click shows the menu, which can
//! switch smoothing off for the app you were just using or for every app.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
    Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics, HICON, HMENU, KillTimer,
    MB_ICONINFORMATION, MB_OK, MF_CHECKED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, MSGFLT_ALLOW,
    PBT_APMRESUMEAUTOMATIC, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW, SM_CXSMICON,
    SetForegroundWindow, SetMenuDefaultItem, SetTimer, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONUP, WM_NULL, WM_POWERBROADCAST,
    WM_RBUTTONUP, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_OVERLAPPED,
};

use crate::config::{self, Config, Loaded, Profile};
use crate::engine::{self, Engine, Reason};
use crate::instance::{TRAY_CLASS, WM_APP_QUIT, WM_APP_RELOAD};
use crate::presets::{self, PRESETS};
use crate::win::{hinstance, make_icon, message_box, shell_open, spawn_self, wide};
use crate::{autostart, target};

const WM_TRAY: u32 = WM_APP + 1;
const TIMER_POLL: usize = 1;
/// One-shot: installs the hook once more a little after unlock or resume.
const TIMER_REHOOK: usize = 2;
const WTS_SESSION_UNLOCK: usize = 0x8;

const ID_SETTINGS: usize = 10;
const ID_TOGGLE_APP: usize = 11;
const ID_TOGGLE_ALL: usize = 12;
const ID_AUTOSTART: usize = 13;
const ID_FOLDER: usize = 14;
const ID_ABOUT: usize = 15;
const ID_EXIT: usize = 16;
/// Preset `i` in the tray menu has id `ID_PRESET + i`.
const ID_PRESET: usize = 100;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

struct Tray {
    hwnd: HWND,
    engine: Engine,
    cfg: Config,
    cfg_time: Option<SystemTime>,
    /// The settings file couldn't be read at startup, so `cfg` holds defaults
    /// that must never be saved over it. Cleared by the first good reload.
    unread: bool,
    /// Profiles "Disable for <app>" created, as it created them, so switching
    /// the app back on can drop a copy nobody changed.
    made_by_toggle: HashMap<String, Profile>,
    icon_on: HICON,
    icon_off: HICON,
    icon_shown: bool,
    /// A balloon (title, text) waiting for the icon to appear.
    pending_balloon: Option<(&'static str, String)>,
    /// The last app the user worked in, as `(exe, path)`, for
    /// "Disable for <app>".
    last_app: Option<(String, String)>,
    /// Hook watchdog: the cursor position and hook call count at the last
    /// poll, and how many polls in a row the cursor moved without the hook
    /// running.
    last_cursor: POINT,
    last_hook_calls: u32,
    stalled_polls: u32,
    /// Stalled polls needed before a rehook. Doubles while rehooking doesn't
    /// help (pointer moves the hook never sees, such as `SetCursorPos`).
    stalls_needed: u32,
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

/// Runs `f` on the tray state, unless it is already in use further up the
/// stack (a menu or message box pumping messages); then the message is
/// simply skipped.
fn with_tray<R>(f: impl FnOnce(&mut Tray) -> R) -> Option<R> {
    TRAY.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        guard.as_mut().map(f)
    })
}

/// Runs the tray until exit. `loaded` says where [`config::load`] got `cfg`;
/// a broken file that was moved aside is reported to the user.
pub fn run(engine: Engine, cfg: Config, loaded: Loaded) {
    unsafe {
        let class = wide(TRAY_CLASS);
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wndproc),
            hInstance: hinstance(),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassExW(&wc);
        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);

        // A real (never shown) top-level window, because message-only
        // windows don't get the TaskbarCreated broadcast.
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("SilkScroll").as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance(),
            std::ptr::null(),
        );
        // An elevated engine would otherwise never hear from Explorer, the
        // settings window or the installer, which run unelevated.
        for msg in [TASKBAR_CREATED.load(Ordering::Relaxed), WM_APP_QUIT, WM_APP_RELOAD] {
            ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, null_mut());
        }

        let icon_size = GetSystemMetrics(SM_CXSMICON).max(16) as u32;
        let first_run = !cfg.welcome_shown;
        let unread = loaded == Loaded::Unread;
        let tray = Tray {
            hwnd,
            engine,
            // An unread file is read again on the next poll.
            cfg_time: if unread { None } else { config::modified_time() },
            unread,
            made_by_toggle: HashMap::new(),
            cfg,
            icon_on: make_icon(icon_size, true),
            icon_off: make_icon(icon_size, false),
            icon_shown: false,
            pending_balloon: None,
            last_app: None,
            last_cursor: POINT::default(),
            last_hook_calls: engine::hook_calls(),
            stalled_polls: 0,
            stalls_needed: 2,
        };
        TRAY.with(|cell| *cell.borrow_mut() = Some(tray));
        with_tray(|t| t.apply());

        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        SetTimer(hwnd, TIMER_POLL, 500, None);

        if first_run {
            with_tray(|t| {
                t.cfg.welcome_shown = true;
                t.save();
            });
            spawn_self(Some("--settings"));
        }
        with_tray(|t| match loaded {
            Loaded::Moved(path) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                t.balloon(
                    "SilkScroll started with default settings",
                    format!(
                        "SilkScroll couldn't read your settings file, so it started with default settings. \
                         The old file was saved as {name}."
                    ),
                );
            }
            Loaded::Unread => {
                t.balloon(
                    "SilkScroll can't read its settings file",
                    "SilkScroll is using the default settings until config.json can be read.".into(),
                );
            }
            _ if first_run => {
                t.balloon("SilkScroll is running", "Click the tray icon any time to open the settings.".into());
            }
            _ => {}
        });

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

impl Tray {
    fn apply(&mut self) {
        engine::set_config(&self.cfg);
        if !self.unread {
            autostart::sync(self.cfg.start_with_windows);
        }
        self.update_icon();
    }

    fn reload(&mut self, force: bool) {
        let time = config::modified_time();
        if force || time != self.cfg_time {
            match config::read() {
                Ok(cfg) => {
                    self.cfg_time = time;
                    self.cfg = cfg;
                    self.unread = false;
                    self.apply();
                }
                // Locked for a moment: read it again on the next poll.
                Err(config::ReadError::Io) => {}
                // Deleted: nothing to lose, the next save writes it again.
                Err(config::ReadError::Missing) => {
                    self.cfg_time = time;
                    self.unread = false;
                }
                // Broken by a hand edit: keep the running settings, and never
                // save over the file, until the next change makes it readable.
                Err(config::ReadError::Invalid) => {
                    self.cfg_time = time;
                    if !self.unread {
                        self.unread = true;
                        self.balloon(
                            "SilkScroll can't read its settings file",
                            "config.json has an error. SilkScroll keeps its current settings and won't save \
                             changes until the file is fixed."
                                .into(),
                        );
                    }
                }
            }
        }
    }

    fn save(&mut self) {
        // Until the real file has been read, changes stay in memory, so the
        // defaults never replace the user's settings.
        if !self.unread {
            let _ = config::save(&self.cfg);
            self.cfg_time = config::modified_time();
        }
        self.apply();
    }

    fn icon_data(&self) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = 1;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        // Colored only while the default profile smooths too; per-app
        // profiles can still be on when it shows "off by default".
        let (icon, tip) = match (self.cfg.enabled, self.cfg.defaults.enabled) {
            (true, true) => (self.icon_on, "SilkScroll"),
            (true, false) => (self.icon_off, "SilkScroll (off by default)"),
            (false, _) => (self.icon_off, "SilkScroll (off for all apps)"),
        };
        data.hIcon = icon;
        copy_into(&mut data.szTip, tip);
        data
    }

    fn update_icon(&mut self) {
        let data = self.icon_data();
        unsafe {
            if self.cfg.show_tray_icon {
                // Explorer may have dropped the icon, or an add that reported
                // failure (say, at sign-in) may have worked after all.
                let (first, second) = if self.icon_shown { (NIM_MODIFY, NIM_ADD) } else { (NIM_ADD, NIM_MODIFY) };
                self.icon_shown = Shell_NotifyIconW(first, &data) != 0 || Shell_NotifyIconW(second, &data) != 0;
                if self.icon_shown {
                    if let Some((title, text)) = self.pending_balloon.take() {
                        self.balloon(title, text);
                    }
                }
            } else if self.icon_shown {
                Shell_NotifyIconW(NIM_DELETE, &data);
                self.icon_shown = false;
            }
        }
    }

    fn remove_icon(&mut self) {
        if self.icon_shown {
            let data = self.icon_data();
            unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
            self.icon_shown = false;
        }
    }

    /// Shows a notification from the tray icon, or once the icon is back.
    fn balloon(&mut self, title: &'static str, text: String) {
        if !self.icon_shown {
            self.pending_balloon = Some((title, text));
            return;
        }
        let mut data = self.icon_data();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        copy_into(&mut data.szInfoTitle, title);
        copy_into(&mut data.szInfo, &text);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    fn track_foreground(&mut self) {
        if let Some(app) = target::foreground_app() {
            self.last_app = Some(app);
        }
    }

    /// Windows removes a low-level hook without telling anyone when it once
    /// answers too slowly. If the mouse moves but the hook doesn't run, put
    /// it back.
    fn watch_hook(&mut self) {
        let mut cursor = POINT::default();
        // Fails while the secure desktop (UAC, lock screen) is up.
        if unsafe { GetCursorPos(&mut cursor) } == 0 {
            return;
        }
        let calls = engine::hook_calls();
        let moved = (cursor.x, cursor.y) != (self.last_cursor.x, self.last_cursor.y);
        let hook_ran = calls != self.last_hook_calls;
        self.stalled_polls = stalled_polls(self.stalled_polls, moved, hook_ran);
        if hook_ran {
            self.stalls_needed = 2;
        }
        self.last_cursor = cursor;
        self.last_hook_calls = calls;
        if self.stalled_polls >= self.stalls_needed {
            self.engine.rehook();
            self.stalled_polls = 0;
            self.stalls_needed = (self.stalls_needed * 2).min(64);
        }
    }

    /// Rehooks now and once more two seconds later, so SilkScroll's hook
    /// also lands after tools that rehook themselves on unlock or resume.
    fn rehook_twice(&self) {
        self.engine.rehook();
        unsafe { SetTimer(self.hwnd, TIMER_REHOOK, 2000, None) };
    }

    fn build_menu(&self) -> HMENU {
        unsafe {
            let menu = CreatePopupMenu();
            let add = |flags: u32, id: usize, text: &str| {
                AppendMenuW(menu, flags, id, wide(text).as_ptr());
            };
            let check = |on: bool| if on { MF_CHECKED } else { 0 };

            // Why the last scroll was or wasn't smoothed.
            let (reason, pid) = engine::last_scroll();
            if reason != Reason::None {
                let text = match target::process_path(pid) {
                    Some(path) => format!("Last scroll in {}: {}", target::exe_name(&path), reason.text()),
                    None => format!("Last scroll: {}", reason.text()),
                };
                add(MF_STRING | MF_GRAYED, 0, &text);
                if reason == Reason::HighResolution {
                    add(MF_STRING | MF_GRAYED, 0, "Untick 'Ignore touchpad' in Settings to smooth it");
                }
                if reason == Reason::Injected {
                    add(MF_STRING | MF_GRAYED, 0, "Set smooth_injected_input in config.json to smooth it");
                }
                add(MF_SEPARATOR, 0, "");
            }
            add(MF_STRING, ID_SETTINGS, "Settings");
            add(MF_SEPARATOR, 0, "");
            match &self.last_app {
                Some((app, _)) => {
                    let disabled = !self.cfg.profile_for(app).enabled;
                    add(MF_STRING | check(disabled), ID_TOGGLE_APP, &format!("Disable for {app}"));
                }
                None => add(MF_STRING | MF_GRAYED, ID_TOGGLE_APP, "Disable for Active App"),
            }
            add(MF_STRING | check(!self.cfg.enabled), ID_TOGGLE_ALL, "Disable for All Apps");
            add(MF_SEPARATOR, 0, "");

            // Quick switch for the default profile's scroll style.
            let preset_menu = CreatePopupMenu();
            let current = presets::matching(&self.cfg.defaults);
            for (i, preset) in PRESETS.iter().enumerate() {
                AppendMenuW(
                    preset_menu,
                    MF_STRING | check(current == Some(i)),
                    ID_PRESET + i,
                    wide(preset.name).as_ptr(),
                );
            }
            if current.is_none() {
                AppendMenuW(preset_menu, MF_STRING | MF_GRAYED | MF_CHECKED, 0, wide("Custom").as_ptr());
            }
            add(MF_POPUP, preset_menu as usize, "Preset (all apps)");
            add(MF_STRING | check(self.cfg.start_with_windows), ID_AUTOSTART, "Start with Windows");
            add(MF_STRING, ID_FOLDER, "Open Settings Folder");
            add(MF_STRING, ID_ABOUT, "About SilkScroll");
            add(MF_SEPARATOR, 0, "");
            add(MF_STRING, ID_EXIT, "Exit");
            SetMenuDefaultItem(menu, ID_SETTINGS as u32, 0);
            menu
        }
    }

    fn on_menu(&mut self, id: usize) {
        match id {
            ID_TOGGLE_APP => {
                if let Some((app, path)) = self.last_app.clone() {
                    toggle_app(&mut self.cfg, &app, &path, &mut self.made_by_toggle);
                    self.save();
                }
            }
            ID_TOGGLE_ALL => {
                self.cfg.enabled = !self.cfg.enabled;
                self.save();
            }
            ID_AUTOSTART => {
                self.cfg.start_with_windows = !self.cfg.start_with_windows;
                self.save();
            }
            ID_FOLDER => shell_open(&config::config_dir().to_string_lossy()),
            _ if (ID_PRESET..ID_PRESET + PRESETS.len()).contains(&id) => {
                PRESETS[id - ID_PRESET].apply(&mut self.cfg.defaults);
                self.save();
            }
            _ => {}
        }
    }
}

/// "Disable for <app>": flips smoothing for `app`. Switching it back on drops
/// a profile that only repeats the defaults, or that this menu made and
/// nobody changed since, so later changes to the defaults and presets reach
/// the app again. `made` remembers the profiles this menu made.
fn toggle_app(cfg: &mut Config, app: &str, path: &str, made: &mut HashMap<String, Profile>) {
    let key = app.to_ascii_lowercase();
    let enabled = !cfg.profile_for(app).enabled;
    let had_profile = cfg.apps.contains_key(&key);
    cfg.add_app(app, Some(path));
    cfg.set_app_enabled(app, enabled);
    let profile = *cfg.profile_for(app);
    if !enabled {
        if !had_profile {
            made.insert(key, profile);
        }
    } else {
        let untouched = made.remove(&key).is_some_and(|m| Profile { enabled: false, ..profile } == m);
        if (untouched && cfg.defaults.enabled) || profile == cfg.defaults {
            cfg.remove_app(app);
        }
    }
}

/// Polls in a row in which the cursor moved but the mouse hook didn't run.
fn stalled_polls(previous: u32, cursor_moved: bool, hook_ran: bool) -> u32 {
    if cursor_moved && !hook_ran { previous + 1 } else { 0 }
}

fn copy_into(dst: &mut [u16], text: &str) {
    let src: Vec<u16> = text.encode_utf16().take(dst.len() - 1).collect();
    dst[..src.len()].copy_from_slice(&src);
    dst[src.len()] = 0;
}

pub fn about_text() -> String {
    format!(
        "SilkScroll {}\n\nSmooth scrolling for every Windows app.\n\nFree and open source under the MIT License.",
        env!("CARGO_PKG_VERSION")
    )
}

fn show_menu(hwnd: HWND) {
    let Some(menu) = with_tray(|t| t.build_menu()) else { return };
    let mut pt = POINT::default();
    let id = unsafe {
        GetCursorPos(&mut pt);
        // Without this the menu would not close when clicking elsewhere.
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        id as usize
    };
    match id {
        0 => {}
        ID_SETTINGS => spawn_self(Some("--settings")),
        ID_ABOUT => {
            message_box(hwnd, &about_text(), "About SilkScroll", MB_OK | MB_ICONINFORMATION);
        }
        ID_EXIT => exit(hwnd),
        other => {
            with_tray(|t| t.on_menu(other));
        }
    }
}

fn exit(hwnd: HWND) {
    with_tray(|t| {
        t.remove_icon();
        t.engine.shutdown();
    });
    unsafe { DestroyWindow(hwnd) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            match lparam as u32 {
                WM_LBUTTONUP => spawn_self(Some("--settings")),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_menu(hwnd),
                _ => {}
            }
            0
        }
        WM_TIMER => {
            match wparam {
                TIMER_POLL => {
                    with_tray(|t| {
                        t.reload(false);
                        t.track_foreground();
                        t.watch_hook();
                        if t.cfg.show_tray_icon && !t.icon_shown {
                            t.update_icon();
                        }
                    });
                }
                TIMER_REHOOK => {
                    unsafe { KillTimer(hwnd, TIMER_REHOOK) };
                    with_tray(|t| t.engine.rehook());
                }
                _ => {}
            }
            0
        }
        WM_APP_RELOAD => {
            with_tray(|t| t.reload(true));
            0
        }
        WM_APP_QUIT | WM_CLOSE => {
            exit(hwnd);
            0
        }
        WM_WTSSESSION_CHANGE => {
            if wparam == WTS_SESSION_UNLOCK {
                with_tray(|t| t.rehook_twice());
            }
            0
        }
        WM_POWERBROADCAST => {
            if wparam == PBT_APMRESUMEAUTOMATIC as usize {
                with_tray(|t| t.rehook_twice());
            }
            1
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ if msg != 0 && msg == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            // Explorer restarted and forgot every tray icon.
            with_tray(|t| {
                t.icon_shown = false;
                t.update_icon();
            });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn re_enabling_an_app_drops_a_plain_copy_of_the_defaults() {
        let mut cfg = Config::default();
        let mut made = HashMap::new();
        toggle_app(&mut cfg, "Chrome.exe", r"C:\Chrome\chrome.exe", &mut made);
        assert!(!cfg.profile_for("chrome.exe").enabled);
        toggle_app(&mut cfg, "Chrome.exe", r"C:\Chrome\chrome.exe", &mut made);
        assert!(!cfg.apps.contains_key("chrome.exe"));
        assert!(!cfg.app_paths.contains_key("chrome.exe"));
        // Later changes to the defaults reach the app again.
        cfg.defaults.step_size_px = 200.0;
        assert_eq!(cfg.profile_for("chrome.exe").step_size_px, 200.0);
    }

    #[test]
    fn re_enabling_an_app_keeps_its_own_settings() {
        let mut cfg = Config::default();
        let mut made = HashMap::new();
        cfg.add_app("code.exe", None);
        cfg.apps.get_mut("code.exe").unwrap().step_size_px = 60.0;
        toggle_app(&mut cfg, "code.exe", "code.exe", &mut made);
        toggle_app(&mut cfg, "code.exe", "code.exe", &mut made);
        assert!(cfg.profile_for("code.exe").enabled);
        assert_eq!(cfg.profile_for("code.exe").step_size_px, 60.0);

        // With the defaults off, an app switched on needs its own profile.
        cfg.defaults.enabled = false;
        toggle_app(&mut cfg, "notepad.exe", "notepad.exe", &mut made);
        assert!(cfg.profile_for("notepad.exe").enabled);
    }

    #[test]
    fn a_copy_the_menu_made_goes_away_even_after_the_defaults_changed() {
        let mut cfg = Config::default();
        let mut made = HashMap::new();
        toggle_app(&mut cfg, "devenv.exe", "devenv.exe", &mut made);
        // Meanwhile a preset changes the defaults.
        cfg.defaults.animation_time_ms = 200.0;
        toggle_app(&mut cfg, "devenv.exe", "devenv.exe", &mut made);
        assert!(!cfg.apps.contains_key("devenv.exe"));
        assert_eq!(cfg.profile_for("devenv.exe").animation_time_ms, 200.0);

        // A copy someone edited after the menu made it stays.
        toggle_app(&mut cfg, "devenv.exe", "devenv.exe", &mut made);
        cfg.apps.get_mut("devenv.exe").unwrap().step_size_px = 80.0;
        toggle_app(&mut cfg, "devenv.exe", "devenv.exe", &mut made);
        assert_eq!(cfg.profile_for("devenv.exe").step_size_px, 80.0);
        assert!(cfg.profile_for("devenv.exe").enabled);
    }

    #[test]
    fn a_lost_hook_needs_two_polls_of_movement_in_a_row() {
        assert_eq!(stalled_polls(0, true, false), 1);
        assert_eq!(stalled_polls(1, true, false), 2);
        // The hook ran, or the mouse sat still: start counting again.
        assert_eq!(stalled_polls(1, true, true), 0);
        assert_eq!(stalled_polls(1, false, false), 0);
    }
}
