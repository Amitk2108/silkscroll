//! The scrolling engine.
//!
//! A low-level mouse hook sees every wheel event before any app does. When an
//! event should be smoothed, the hook swallows it and passes the distance to
//! the animator thread, which replays it as a quick series of small wheel
//! events through `SendInput`, one per display frame. Those injected events
//! carry [`INJECTED_MARK`] and pass through the hook untouched.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HANDLE, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFOEXW,
    MonitorFromPoint,
};
use windows_sys::Win32::Media::timeBeginPeriod;
use windows_sys::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, GetCurrentThread, GetCurrentThreadId, INFINITE,
    SetThreadPriority, SetWaitableTimer, THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_TIME_CRITICAL, TIMER_ALL_ACCESS,
    WaitForSingleObject,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VK_CONTROL, VK_LBUTTON,
    VK_LWIN, VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_RWIN, VK_SHIFT, VK_XBUTTON1, VK_XBUTTON2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetCursorPos, GetMessageW, HC_ACTION, HHOOK, IsHungAppWindow, LLMHF_INJECTED,
    LLMHF_LOWER_IL_INJECTED, MSG, MSLLHOOKSTRUCT, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_MOUSE_LL, WM_APP, WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEWHEEL, WM_QUIT,
    WM_RBUTTONDOWN, WM_USER, WM_XBUTTONDOWN,
};

use crate::animator::{AxisAnimator, units_for};
use crate::config::{Config, Profile};
use crate::target::{self, AppCache};
use crate::win::{hinstance, key_down};

/// Tags the wheel events SilkScroll injects ("SILK").
pub const INJECTED_MARK: usize = 0x5349_4C4B;
/// Tags the notches `examples/wheel_probe.rs` sends ("SILP"). Wheel input
/// other programs inject passes through untouched, except this, so the probe
/// can still measure the smoothing.
pub const PROBE_MARK: usize = 0x5349_4C50;
/// Pen and touch input arrive as mouse messages with this signature in the
/// top three bytes of `dwExtraInfo`.
const PEN_OR_TOUCH: usize = 0xFF51_5700;

/// Apps SilkScroll leaves alone unless the user gave them a profile: remote
/// desktop, remote control, streaming and virtual machine clients pass the
/// wheel on to another computer, which scrolls it itself.
const PASS_THROUGH_APPS: [&str; 17] = [
    "mstsc.exe",
    "msrdc.exe",
    "vmconnect.exe",
    "wfica32.exe",
    "cdviewer.exe",
    "vmware-view.exe",
    "vmware-remotemks.exe",
    "anydesk.exe",
    "teamviewer.exe",
    "rustdesk.exe",
    "parsecd.exe",
    "moonlight.exe",
    "streaming_client.exe",
    "vmware.exe",
    "vmware-vmx.exe",
    "virtualboxvm.exe",
    "gamebar.exe",
];

/// After a touchpad or high-resolution wheel reports a fraction of a notch,
/// whole notches within this many milliseconds belong to the same stream.
const HIGH_RESOLUTION_HOLD_MS: u32 = 500;

const WM_APP_REHOOK: u32 = WM_APP + 1;

/// Keys and buttons that make the wheel do something other than scroll.
const SHORTCUT_KEYS: [u16; 9] =
    [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_XBUTTON1, VK_XBUTTON2];

#[derive(Clone, Copy)]
enum Axis {
    Vertical,
    Horizontal,
}

enum Command {
    Scroll {
        axis: Axis,
        units: f64,
        profile: Profile,
        /// When the notch happened, on the engine's clock ([`clock_ms`]).
        at_ms: f64,
        /// Top-level window receiving it (an `HWND`, which isn't `Send`).
        root: isize,
        /// The window inside it that gets the wheel.
        leaf: isize,
        /// The app has its own profile, which smooths WPF content too.
        wpf_ok: bool,
        /// Whether Shift was down.
        shift: bool,
    },
    Stop,
}

/// What the engine did with the most recent real wheel event. The tray menu
/// shows it, so a pass-through doesn't look like SilkScroll is broken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    None,
    Smoothed,
    Paused,
    HighResolution,
    Shortcut,
    NoWindow,
    NotResponding,
    Elevated,
    Fullscreen,
    Unsupported,
    RemoteOrVm,
    AppOff,
    HorizontalOff,
    Injected,
    Failed,
}

impl Reason {
    const ALL: [Reason; 15] = [
        Reason::None,
        Reason::Smoothed,
        Reason::Paused,
        Reason::HighResolution,
        Reason::Shortcut,
        Reason::NoWindow,
        Reason::NotResponding,
        Reason::Elevated,
        Reason::Fullscreen,
        Reason::Unsupported,
        Reason::RemoteOrVm,
        Reason::AppOff,
        Reason::HorizontalOff,
        Reason::Injected,
        Reason::Failed,
    ];

    /// Short user-facing explanation.
    pub fn text(self) -> &'static str {
        match self {
            Reason::None => "",
            Reason::Smoothed => "smoothed",
            Reason::Paused => "SilkScroll is turned off",
            Reason::HighResolution => "touchpad or high-resolution wheel, left alone",
            Reason::Shortcut => "Ctrl, Alt, Win, Shift or a mouse button held, passed through",
            Reason::NoWindow => "no window there",
            Reason::NotResponding => "app not responding, passed through",
            Reason::Elevated => "runs as administrator; Windows blocks smoothing",
            Reason::Fullscreen => "fullscreen app or game, skipped",
            Reason::Unsupported => "scrolls in fixed steps, passed through",
            Reason::RemoteOrVm => "remote, streaming or virtual machine app, passed through",
            Reason::AppOff => "smoothing is off for this app",
            Reason::HorizontalOff => "horizontal smoothing is off",
            Reason::Injected => "sent by another program, passed through",
            Reason::Failed => "the animator stopped; restart SilkScroll",
        }
    }
}

static CONFIG: RwLock<Option<Arc<Config>>> = RwLock::new(None);
static COMMANDS: OnceLock<Sender<Command>> = OnceLock::new();
static ORIGIN: OnceLock<Instant> = OnceLock::new();
static HOOK_CALLS: AtomicU32 = AtomicU32::new(0);
static LAST_REASON: AtomicU8 = AtomicU8::new(0);
static LAST_PID: AtomicU32 = AtomicU32::new(0);

/// Makes the hook use `cfg` from the next wheel event on.
pub fn set_config(cfg: &Config) {
    if let Ok(mut slot) = CONFIG.write() {
        *slot = Some(Arc::new(cfg.clone()));
    }
    if !cfg.enabled {
        send(Command::Stop);
    }
}

fn current_config() -> Option<Arc<Config>> {
    CONFIG.read().ok()?.clone()
}

fn send(command: Command) -> bool {
    COMMANDS.get().is_some_and(|tx| tx.send(command).is_ok())
}

/// How many times the mouse hook has run. The tray compares it with cursor
/// movement to notice a hook that Windows removed.
pub fn hook_calls() -> u32 {
    HOOK_CALLS.load(Relaxed)
}

/// The decision for the most recent real wheel event and the process ID it
/// was aimed at (0 if unknown).
pub fn last_scroll() -> (Reason, u32) {
    let reason = Reason::ALL.get(LAST_REASON.load(Relaxed) as usize).copied().unwrap_or(Reason::None);
    (reason, LAST_PID.load(Relaxed))
}

/// The engine's clock, in milliseconds. The hook stamps each notch with it
/// and the animator samples motion on it, so acceleration and timing follow
/// when things really happened, not when the animator got to them.
fn clock_ms(at: Instant) -> f64 {
    at.saturating_duration_since(*ORIGIN.get_or_init(Instant::now)).as_secs_f64() * 1000.0
}

pub struct Engine {
    hook_thread: u32,
}

/// Starts the animator and the mouse hook on their own threads.
pub fn start(cfg: &Config) -> Engine {
    ORIGIN.get_or_init(Instant::now);
    set_config(cfg);

    let (tx, rx) = mpsc::channel();
    let _ = COMMANDS.set(tx);
    thread::Builder::new()
        .name("animator".into())
        .spawn(move || animator_loop(rx))
        .expect("failed to start the animator thread");

    let (ready_tx, ready_rx) = mpsc::channel();
    thread::Builder::new()
        .name("mouse-hook".into())
        .spawn(move || hook_loop(ready_tx))
        .expect("failed to start the mouse hook thread");

    Engine { hook_thread: ready_rx.recv().unwrap_or(0) }
}

impl Engine {
    /// Installs the hook again. Windows quietly removes a low-level hook that
    /// once answers too slowly (say, while the PC is swapping), so the tray
    /// calls this when the hook stops seeing the mouse, and after unlock or
    /// resume.
    pub fn rehook(&self) {
        unsafe { PostThreadMessageW(self.hook_thread, WM_APP_REHOOK, 0, 0) };
    }

    pub fn shutdown(&self) {
        send(Command::Stop);
        unsafe { PostThreadMessageW(self.hook_thread, WM_QUIT, 0, 0) };
    }
}

// ---------------------------------------------------------------------------
// Mouse hook

thread_local! {
    static APPS: RefCell<AppCache> = RefCell::new(AppCache::default());
    /// Hook time of the latest fractional wheel delta, for the vertical and
    /// the horizontal wheel.
    static LAST_FRACTION: [Cell<Option<u32>>; 2] = const { [Cell::new(None), Cell::new(None)] };
}

fn hook_loop(ready: Sender<u32>) {
    unsafe {
        // The hook runs on this thread's message loop; any delay here is a
        // delay for every mouse event on the system.
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let mut msg: MSG = std::mem::zeroed();
        PeekMessageW(&mut msg, null_mut(), WM_USER, WM_USER, PM_NOREMOVE);
        let _ = ready.send(GetCurrentThreadId());

        let mut hook = install_hook();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_APP_REHOOK {
                // Install the new hook before removing the old one, so no
                // wheel event slips through in between. If installing fails,
                // keep the old one; the tray will ask again.
                let fresh = install_hook();
                if !fresh.is_null() {
                    if !hook.is_null() {
                        UnhookWindowsHookEx(hook);
                    }
                    hook = fresh;
                }
            }
        }
        if !hook.is_null() {
            UnhookWindowsHookEx(hook);
        }
    }
}

unsafe fn install_hook() -> HHOOK {
    unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), hinstance(), 0) }
}

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    HOOK_CALLS.fetch_add(1, Relaxed);
    if code == HC_ACTION as i32 {
        let message = wparam as u32;
        match message {
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
                let horizontal = message == WM_MOUSEHWHEEL;
                let swallowed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| intercept(horizontal, info)))
                    .unwrap_or(false);
                if swallowed {
                    return 1;
                }
            }
            // A click stops the glide, the way a tap stops a fling on a
            // touchscreen. The click itself always goes through. Sent even
            // when nothing seems to move, so it can't overtake a notch that
            // is still on its way to the animator.
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
                send(Command::Stop);
            }
            _ => {}
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

/// Decides whether to smooth one wheel event. Returns true if the event was
/// handed to the animator and must not reach the app.
fn intercept(horizontal: bool, info: &MSLLHOOKSTRUCT) -> bool {
    // Our own replayed events, and pen or touch input.
    if info.dwExtraInfo == INJECTED_MARK || info.dwExtraInfo & 0xFFFF_FF00 == PEN_OR_TOUCH {
        return false;
    }
    let Some(cfg) = current_config() else { return false };
    // Wheel input other programs inject (scripts, remappers, remote tools)
    // already scrolls exactly the amount they asked for.
    let injected = info.flags & (LLMHF_INJECTED | LLMHF_LOWER_IL_INJECTED) != 0;
    if injected && info.dwExtraInfo != PROBE_MARK && !cfg.smooth_injected_input {
        LAST_REASON.store(Reason::Injected as u8, Relaxed);
        LAST_PID.store(0, Relaxed);
        return false;
    }
    let delta = (info.mouseData >> 16) as u16 as i16 as i32;
    if delta == 0 {
        return false;
    }
    let (reason, pid) = decide(&cfg, horizontal, delta, info);
    LAST_REASON.store(reason as u8, Relaxed);
    LAST_PID.store(pid, Relaxed);
    reason == Reason::Smoothed
}

/// The pass-through rules, cheapest first. Returns [`Reason::Smoothed`] once
/// the event has been handed to the animator.
fn decide(cfg: &Config, horizontal: bool, delta: i32, info: &MSLLHOOKSTRUCT) -> (Reason, u32) {
    if !cfg.enabled {
        return (Reason::Paused, 0);
    }
    // Touchpads and free-spinning high-resolution wheels report fractions of
    // a notch and already scroll smoothly.
    if cfg.ignore_touchpad && LAST_FRACTION.with(|last| high_resolution(delta, info.time, &last[horizontal as usize])) {
        return (Reason::HighResolution, 0);
    }
    // Ctrl/Alt/Win + wheel mean zoom and other shortcuts, not scrolling, and
    // so does the wheel with a mouse button held (tab-switching gestures).
    if SHORTCUT_KEYS.into_iter().any(key_down) {
        return (Reason::Shortcut, 0);
    }

    let Some(target) = target::wheel_target(info.pt) else { return (Reason::NoWindow, 0) };
    let pid = target::app_pid(target.root);
    if unsafe { IsHungAppWindow(target.root) } != 0 {
        return (Reason::NotResponding, pid);
    }
    let app = APPS.with(|cache| cache.borrow_mut().get(pid));
    if !app.can_inject {
        return (Reason::Elevated, pid);
    }
    // Controls that step per message never gain from smoothing. The app-wide
    // guesses after them give way to a profile the user made for the app.
    if target::step_control(&target) {
        return (Reason::Unsupported, pid);
    }
    let own_profile = cfg.apps.contains_key(&app.exe);
    if !own_profile && PASS_THROUGH_APPS.contains(&app.exe.as_str()) {
        return (Reason::RemoteOrVm, pid);
    }
    if !own_profile && target::wpf(&target) {
        return (Reason::Unsupported, pid);
    }
    // A captured pointer means you're playing, even in an app with a profile.
    if cfg.skip_fullscreen_apps
        && (target::cursor_captured(target.root)
            || (!own_profile && (app.is_game || target::is_fullscreen(target.root))))
    {
        return (Reason::Fullscreen, pid);
    }
    let profile = *cfg.profile_for(&app.exe);
    if !profile.enabled {
        return (Reason::AppOff, pid);
    }

    let shift = key_down(VK_SHIFT);
    let (axis, mut delta) = if horizontal {
        if !profile.horizontal_smoothing {
            return (Reason::HorizontalOff, pid);
        }
        (Axis::Horizontal, delta)
    } else if shift {
        if !profile.shift_for_horizontal {
            // Apps turn Shift + wheel into sideways scrolling themselves. A
            // smoothed copy would have to stop short the moment Shift is let
            // go, or turn into vertical scrolling.
            return (Reason::Shortcut, pid);
        }
        // Wheel up scrolls left, like Shift + wheel in browsers.
        (Axis::Horizontal, -delta)
    } else {
        (Axis::Vertical, delta)
    };
    if profile.reverse_direction {
        delta = -delta;
    }

    let command = Command::Scroll {
        axis,
        units: units_for(delta, &profile),
        profile,
        at_ms: clock_ms(Instant::now()),
        root: target.root as isize,
        leaf: target.leaf as isize,
        wpf_ok: own_profile,
        shift,
    };
    (if send(command) { Reason::Smoothed } else { Reason::Failed }, pid)
}

/// Whether a wheel event with `delta` at hook time `time` comes from a
/// touchpad or a high-resolution wheel. Such devices report fractions of a
/// notch, but now and then a whole one; those belong to the same stream.
fn high_resolution(delta: i32, time: u32, last_fraction: &Cell<Option<u32>>) -> bool {
    if delta % 120 != 0 {
        last_fraction.set(Some(time));
        return true;
    }
    last_fraction.get().is_some_and(|t| time.wrapping_sub(t) < HIGH_RESOLUTION_HOLD_MS)
}

// ---------------------------------------------------------------------------
// Animator

/// Everything in motion, and what it belongs to.
#[derive(Default)]
struct Motion {
    vertical: AxisAnimator,
    horizontal: AxisAnimator,
    /// The top-level window the motion is for.
    owner: isize,
    /// The window inside it that got the latest notch.
    leaf: isize,
    /// The app's own profile lets WPF content be smoothed.
    wpf_ok: bool,
    /// Whether Shift was down for the latest notch.
    shift: bool,
}

impl Motion {
    /// Applies one command. Returns whether anything is moving afterwards.
    fn apply(&mut self, command: Command) -> bool {
        match command {
            Command::Scroll { axis, units, profile, at_ms, root, leaf, wpf_ok, shift } => {
                // A notch for another window, or with Shift pressed or
                // released, starts fresh instead of joining the old motion.
                if root != self.owner || shift != self.shift {
                    self.stop();
                    self.owner = root;
                    self.shift = shift;
                }
                self.leaf = leaf;
                self.wpf_ok = wpf_ok;
                match axis {
                    Axis::Vertical => self.vertical.push(at_ms, units, &profile),
                    Axis::Horizontal => self.horizontal.push(at_ms, units, &profile),
                }
            }
            Command::Stop => self.stop(),
        }
        !self.is_idle()
    }

    fn stop(&mut self) {
        self.vertical.stop();
        self.horizontal.stop();
    }

    fn is_idle(&self) -> bool {
        self.vertical.is_idle() && self.horizontal.is_idle()
    }

    /// The rest of the glide would now do something else than scroll the
    /// window it started in: Ctrl, Alt or Win is down (the injected events
    /// would zoom or trigger shortcuts), Shift changed while scrolling
    /// vertically (they would scroll sideways), or the wheel now goes to
    /// another window, or to a control inside it that smoothing would make
    /// jump (see [`target::step_control`]).
    fn interrupted(&self) -> bool {
        let mut pt = POINT::default();
        unsafe { GetCursorPos(&mut pt) };
        let target = target::wheel_target(pt);
        let refuses = target.as_ref().is_some_and(|t| {
            t.leaf as isize != self.leaf && (target::step_control(t) || (!self.wpf_ok && target::wpf(t)))
        });
        self.cancelled_by(
            [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(key_down),
            key_down(VK_SHIFT),
            target.map(|t| (t.root as isize, t.leaf as isize)),
            refuses,
        )
    }

    /// The rules of [`Motion::interrupted`], given what it saw: Ctrl, Alt or
    /// Win down, Shift down, the wheel's target as `(root, leaf)`, and whether
    /// that leaf would refuse smoothing.
    fn cancelled_by(
        &self,
        shortcut_down: bool,
        shift_down: bool,
        target: Option<(isize, isize)>,
        refuses: bool,
    ) -> bool {
        let shift_changed = shift_down != self.shift && !self.vertical.is_idle();
        let elsewhere = match target {
            None => true,
            Some((root, leaf)) => root != self.owner || (leaf != self.leaf && refuses),
        };
        shortcut_down || shift_changed || elsewhere
    }
}

fn animator_loop(commands: Receiver<Command>) {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let timer = FrameTimer::new();
    let mut motion = Motion::default();
    let mut frame = Duration::from_millis(16);
    let mut next = Instant::now();

    loop {
        if motion.is_idle() {
            // Nothing moving: sleep until the next wheel event.
            let Ok(command) = commands.recv() else { return };
            if !motion.apply(command) {
                continue;
            }
            let mut pt = POINT::default();
            unsafe { GetCursorPos(&mut pt) };
            frame = refresh_interval(pt);
            // The first frame goes out right away.
            next = Instant::now().checked_sub(frame).unwrap_or_else(Instant::now);
        }

        // Frames follow fixed deadlines, so the time spent injecting doesn't
        // add up and each display frame gets one update. A late wake runs
        // right away instead of sending a burst to catch up.
        next += frame;
        let now = Instant::now();
        if next > now {
            timer.sleep(next - now);
        } else {
            next = now;
        }
        let owner = motion.owner;
        while let Ok(command) = commands.try_recv() {
            motion.apply(command);
        }
        if motion.is_idle() {
            continue;
        }
        if motion.owner != owner {
            // The new window may be on a monitor with another refresh rate.
            let mut pt = POINT::default();
            unsafe { GetCursorPos(&mut pt) };
            frame = refresh_interval(pt);
        }
        if motion.interrupted() {
            motion.stop();
            continue;
        }
        // Sample on the deadline, not on the moment the timer fired, so the
        // steps stay even, and one frame ahead: apps show what they get now
        // on their next frame.
        let at = clock_ms(next + frame);
        inject(motion.vertical.tick(at), motion.horizontal.tick(at));
    }
}

fn inject(vertical: i32, horizontal: i32) {
    let mut inputs = Vec::new();
    for (amount, flag) in [(vertical, MOUSEEVENTF_WHEEL), (horizontal, MOUSEEVENTF_HWHEEL)] {
        for part in wheel_events(amount) {
            inputs.push(INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: part as u32,
                        dwFlags: flag,
                        time: 0,
                        dwExtraInfo: INJECTED_MARK,
                    },
                },
            });
        }
    }
    if !inputs.is_empty() {
        unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size_of::<INPUT>() as i32) };
    }
}

/// Splits one frame's wheel units into events apps can read: they take the
/// delta as a 16-bit number, so a bigger one would wrap around and scroll
/// backwards.
fn wheel_events(mut amount: i32) -> Vec<i32> {
    const MAX: i32 = 32_640; // 272 notches
    let mut parts = Vec::new();
    while amount != 0 {
        let part = amount.clamp(-MAX, MAX);
        parts.push(part);
        amount -= part;
    }
    parts
}

/// One frame of the display under the pointer, so the scroll updates as often
/// as that screen can show it.
fn refresh_interval(pt: POINT) -> Duration {
    let hz = unsafe {
        let mut monitor: MONITORINFOEXW = std::mem::zeroed();
        monitor.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let found = GetMonitorInfoW(
            MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY),
            (&mut monitor as *mut MONITORINFOEXW).cast(),
        ) != 0;
        let device = if found { monitor.szDevice.as_ptr() } else { std::ptr::null() };
        let mut mode: DEVMODEW = std::mem::zeroed();
        mode.dmSize = size_of::<DEVMODEW>() as u16;
        let ok = EnumDisplaySettingsW(device, ENUM_CURRENT_SETTINGS, &mut mode) != 0;
        if ok && mode.dmDisplayFrequency > 1 { mode.dmDisplayFrequency } else { 60 }
    };
    Duration::from_secs_f64(1.0 / refresh_rate(hz))
}

/// Windows reports 59.94 Hz (and the other NTSC rates) rounded down to 59;
/// pacing at 59 instead would leave an empty frame about once a second.
/// Capped at 360 Hz: above that a frame moves less than a wheel unit, and
/// more events per notch only burden apps that handle each one.
fn refresh_rate(reported_hz: u32) -> f64 {
    let hz = reported_hz.clamp(60, 360);
    if reported_hz == hz - 1 || (reported_hz > 60 && (reported_hz + 1) % 30 == 0) {
        ((reported_hz + 1) as f64 * 1000.0 / 1001.0).min(360.0)
    } else {
        hz as f64
    }
}

/// Sleeps with sub-millisecond precision where Windows supports it.
struct FrameTimer(HANDLE);

impl FrameTimer {
    fn new() -> Self {
        let handle = unsafe {
            CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        if handle.is_null() {
            // Older Windows: make thread::sleep accurate to about 1 ms.
            unsafe { timeBeginPeriod(1) };
        }
        FrameTimer(handle)
    }

    fn sleep(&self, duration: Duration) {
        if self.0.is_null() {
            thread::sleep(duration);
            return;
        }
        let due = -((duration.as_nanos() / 100) as i64);
        unsafe {
            if SetWaitableTimer(self.0, &due, 0, None, std::ptr::null(), 0) == 0 {
                thread::sleep(duration);
                return;
            }
            WaitForSingleObject(self.0, INFINITE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touchpad_streams_are_left_alone_including_their_whole_notches() {
        let last = Cell::new(None);
        // A plain wheel.
        assert!(!high_resolution(120, 1_000, &last));
        assert!(!high_resolution(-240, 1_050, &last));
        // A touchpad stream, with a whole notch in the middle of it.
        assert!(high_resolution(36, 2_000, &last));
        assert!(high_resolution(120, 2_030, &last));
        assert!(high_resolution(-12, 2_060, &last));
        // Long after the stream ended, the wheel is a wheel again.
        assert!(!high_resolution(120, 2_600, &last));
        // The hook clock wraps around after 49.7 days.
        let last = Cell::new(Some(u32::MAX - 10));
        assert!(high_resolution(120, 20, &last));
    }

    #[test]
    fn a_glide_is_cancelled_when_its_injected_events_would_do_something_else() {
        let (root, leaf) = (10, 11);
        let mut m = Motion { owner: root, leaf, ..Motion::default() };
        m.vertical.push(0.0, 120.0, &Profile::default());
        let here = Some((root, leaf));
        assert!(!m.cancelled_by(false, false, here, false));
        assert!(m.cancelled_by(true, false, here, false), "Ctrl/Alt/Win would turn it into zoom or shortcuts");
        assert!(m.cancelled_by(false, true, here, false), "Shift would turn a vertical glide sideways");
        assert!(m.cancelled_by(false, false, Some((20, 21)), false), "another window would get the rest");
        assert!(m.cancelled_by(false, false, None, false), "no window would get the rest");
        // Another control in the same window: only one that refuses smoothing.
        assert!(!m.cancelled_by(false, false, Some((root, 12)), false));
        assert!(m.cancelled_by(false, false, Some((root, 12)), true));

        // A sideways glide from Shift + wheel survives letting go of Shift.
        let mut sideways = Motion { owner: root, leaf, shift: true, ..Motion::default() };
        sideways.horizontal.push(0.0, 120.0, &Profile::default());
        assert!(!sideways.cancelled_by(false, false, here, false));
    }

    #[test]
    fn refresh_rates_are_read_exactly() {
        assert_eq!(refresh_rate(144), 144.0);
        assert_eq!(refresh_rate(60), 60.0);
        assert!((refresh_rate(59) - 59.94).abs() < 0.01);
        assert!((refresh_rate(119) - 119.88).abs() < 0.01);
        assert!((refresh_rate(239) - 239.76).abs() < 0.01);
        assert_eq!(refresh_rate(165), 165.0);
        assert_eq!(refresh_rate(30), 60.0);
        assert_eq!(refresh_rate(500), 360.0);
        assert_eq!(refresh_rate(479), 360.0);
        assert!((refresh_rate(359) - 359.64).abs() < 0.01);
    }

    #[test]
    fn huge_frames_are_split_into_events_apps_can_read() {
        assert_eq!(wheel_events(0), Vec::<i32>::new());
        assert_eq!(wheel_events(-144), vec![-144]);
        assert_eq!(wheel_events(70_000), vec![32_640, 32_640, 4_720]);
        assert_eq!(wheel_events(-40_000), vec![-32_640, -7_360]);
    }

    #[test]
    fn reasons_round_trip_through_the_atomic() {
        for (i, reason) in Reason::ALL.into_iter().enumerate() {
            assert_eq!(reason as usize, i);
        }
    }
}
