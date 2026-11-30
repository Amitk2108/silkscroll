//! Wheel probe: a diagnostic window that timestamps every wheel event it gets,
//! so SilkScroll's output can be measured before and after a change.
//!
//! ```text
//! cargo run --release --example wheel_probe -- --inject 1
//! cargo run --release --example wheel_probe -- --inject 3 --interval 300 --verbose
//! cargo run --release --example wheel_probe -- --inject 1 --raw
//! cargo run --release --example wheel_probe -- --inject 1 --leave-after 100
//! cargo run --release --example wheel_probe -- --inject 1 --ctrl-after 100
//! cargo run --release --example wheel_probe -- --inject 1 --click-after 100
//! cargo run --release --example wheel_probe -- --seconds 10    (scroll over the window yourself)
//! ```
//!
//! - `--inject N` moves the pointer into window A and sends N wheel notches
//!   with `SendInput`, `--interval MS` apart (default 600), each of `--delta D`
//!   units (default 120; negative scrolls down). The pointer is put back where it
//!   was at the end.
//! - The notches carry `PROBE_MARK` ("SILP"), which SilkScroll smooths like a
//!   real wheel even though it is injected input. `--raw` sends them unmarked,
//!   like any other program would; SilkScroll leaves those alone, so each notch
//!   should arrive as one untouched event of D units.
//! - `--seconds S` sets how long to listen (default: 10 s without `--inject`,
//!   otherwise until 1 s after the last action). `--verbose` prints every event.
//! - Safety checks, each timed from the first notch. A correct engine gets no
//!   SilkScroll ("SILK") event after the trigger, except sometimes one after a
//!   click or the Ctrl press: a frame that was already on its way through
//!   Windows when the key or button went down (a few wheel units; apps that
//!   add up deltas to whole notches, such as browsers, ignore it):
//!   - `--leave-after MS` opens window B to the right of A and moves the pointer
//!     into B (later notches are skipped).
//!   - `--ctrl-after MS` brings A to the foreground, then holds Ctrl for 150 ms.
//!   - `--click-after MS` left-clicks inside A.
//!
//! The output is `key=value` lines. Event times are QPC readings taken when the
//! message arrives, in ms since start; a notch's `first_ms` and `t50/t90/t100_ms`
//! are ms after that notch was sent. `tN` is when the running total reaches
//! (k + N%) notches' worth, a notch being the average delivered per notch, so it
//! stays meaningful when glides overlap. Events are counted by their
//! `GetMessageExtraInfo` tag: `silk` (SilkScroll's own) or `other`.

use std::cell::{Cell, RefCell};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
use windows_sys::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VK_CONTROL,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// Mark on the wheel events SilkScroll injects (`engine::INJECTED_MARK`, "SILK").
const SILK_MARK: usize = 0x5349_4C4B;
/// Mark on the probe's notches (`engine::PROBE_MARK`, "SILP"): smoothed although injected.
const PROBE_MARK: usize = 0x5349_4C50;
const WM_DONE: u32 = WM_APP + 7;
const MK_CONTROL: usize = 0x0008;
/// A pause this long between events ends a burst of motion.
const BURST_GAP_MS: f64 = 50.0;
/// Quiet time that ends a run once all actions are done.
const QUIET_MS: f64 = 300.0;
/// Time before the first notch, so the windows are up.
const LEAD_MS: f64 = 300.0;
const CTRL_HOLD_MS: f64 = 150.0;

#[derive(Clone, Copy)]
struct Ev {
    t: f64,
    delta: i32,
    tag: usize,
    ctrl: bool,
    in_b: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Action {
    Notch,
    Leave,
    CtrlDown,
    CtrlUp,
    Click,
}

/// What the injector thread did, in ms since start.
struct Log {
    sends: Vec<f64>,
    leave: Option<f64>,
    ctrl_down: Option<f64>,
    ctrl_up: Option<f64>,
    click: Option<f64>,
    notes: Vec<&'static str>,
}

static LOG: Mutex<Log> =
    Mutex::new(Log { sends: Vec::new(), leave: None, ctrl_down: None, ctrl_up: None, click: None, notes: Vec::new() });
/// QPC at start and QPC ticks per millisecond.
static T0: OnceLock<(i64, f64)> = OnceLock::new();
static STOP: AtomicBool = AtomicBool::new(false);
static CTRL_DOWN: AtomicBool = AtomicBool::new(false);
/// Window A, for the console handler, which runs on its own thread.
static WINDOW_A_BITS: AtomicUsize = AtomicUsize::new(0);
/// Arrival time (ms since start, as f64 bits) of the latest wheel event.
static LAST_EVENT: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static EVENTS: RefCell<Vec<Ev>> = const { RefCell::new(Vec::new()) };
    static WINDOW_A: Cell<HWND> = const { Cell::new(null_mut()) };
    /// When the probe's own Ctrl press, click and move into window B reached
    /// the windows. Input arrives in order, so any event after one of these
    /// was sent after the action.
    static CTRL_SEEN: Cell<Option<f64>> = const { Cell::new(None) };
    static CLICK_SEEN: Cell<Option<f64>> = const { Cell::new(None) };
    static LEAVE_SEEN: Cell<Option<f64>> = const { Cell::new(None) };
}

fn qpc() -> i64 {
    let mut v = 0;
    unsafe { QueryPerformanceCounter(&mut v) };
    v
}

fn qpc_ms(q: i64) -> f64 {
    let (start, per_ms) = *T0.get().expect("clock started");
    (q - start) as f64 / per_ms
}

fn now_ms() -> f64 {
    qpc_ms(qpc())
}

/// Waits until `t` ms since start; false when the run is being stopped.
fn wait_until(t: f64) -> bool {
    loop {
        if STOP.load(Ordering::SeqCst) {
            return false;
        }
        let left = t - now_ms();
        if left <= 0.0 {
            return true;
        }
        if left > 2.0 {
            std::thread::sleep(Duration::from_secs_f64((left - 1.5).min(20.0) / 1000.0));
        } else {
            std::hint::spin_loop();
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEWHEEL => {
            let t = now_ms();
            let tag = unsafe { GetMessageExtraInfo() } as usize;
            let delta = ((wparam >> 16) & 0xFFFF) as u16 as i16 as i32;
            let ev = Ev { t, delta, tag, ctrl: wparam & MK_CONTROL != 0, in_b: hwnd != WINDOW_A.get() };
            EVENTS.with_borrow_mut(|events| events.push(ev));
            LAST_EVENT.store(t.to_bits(), Ordering::SeqCst);
            0
        }
        WM_KEYDOWN if wparam == VK_CONTROL as usize && CTRL_SEEN.get().is_none() => {
            CTRL_SEEN.set(Some(now_ms()));
            0
        }
        WM_LBUTTONDOWN if CLICK_SEEN.get().is_none() => {
            CLICK_SEEN.set(Some(now_ms()));
            0
        }
        WM_MOUSEMOVE if hwnd != WINDOW_A.get() && LEAVE_SEEN.get().is_none() => {
            LEAVE_SEEN.set(Some(now_ms()));
            0
        }
        WM_DONE => {
            unsafe { PostQuitMessage(0) };
            0
        }
        WM_DESTROY if hwnd == WINDOW_A.get() => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn opt(name: &str) -> Option<f64> {
    let args: Vec<String> = std::env::args().collect();
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok())
}

fn arg(name: &str, default: f64) -> f64 {
    opt(name).unwrap_or(default)
}

fn flag(name: &str) -> bool {
    std::env::args().any(|a| a == name)
}

fn send(input: INPUT) {
    unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) };
}

fn send_mouse(flags: u32, data: i32, extra: usize) {
    let mi = MOUSEINPUT { dx: 0, dy: 0, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: extra };
    send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } });
}

fn send_ctrl(up: bool) {
    let flags = if up { KEYEVENTF_KEYUP } else { 0 };
    let ki = KEYBDINPUT { wVk: VK_CONTROL, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 };
    send(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } });
}

fn release_ctrl() {
    if CTRL_DOWN.swap(false, Ordering::SeqCst) {
        send_ctrl(true);
    }
}

/// Stops the injector and releases Ctrl however main exits (return or panic).
struct StopGuard;

impl Drop for StopGuard {
    fn drop(&mut self) {
        STOP.store(true, Ordering::SeqCst);
        release_ctrl();
    }
}

/// Releases Ctrl and ends the message loop however the injector thread exits.
struct Finish(usize);

impl Drop for Finish {
    fn drop(&mut self) {
        release_ctrl();
        unsafe { PostMessageW(self.0 as HWND, WM_DONE, 0, 0) };
    }
}

/// Console Ctrl+C or close: release Ctrl and end the run normally, instead of
/// letting Windows kill the process in the middle of an action.
unsafe extern "system" fn on_console(_: u32) -> windows_sys::core::BOOL {
    STOP.store(true, Ordering::SeqCst);
    release_ctrl();
    unsafe { PostMessageW(WINDOW_A_BITS.load(Ordering::SeqCst) as HWND, WM_DONE, 0, 0) };
    1
}

/// The injector's timeline: notches from `LEAD_MS`, actions timed from the first notch.
fn schedule(
    inject: usize,
    interval: f64,
    leave: Option<f64>,
    ctrl: Option<f64>,
    click: Option<f64>,
) -> Vec<(f64, Action)> {
    let mut plan: Vec<(f64, Action)> = (0..inject).map(|i| (LEAD_MS + i as f64 * interval, Action::Notch)).collect();
    plan.extend(leave.map(|ms| (LEAD_MS + ms, Action::Leave)));
    plan.extend(ctrl.map(|ms| (LEAD_MS + ms, Action::CtrlDown)));
    plan.extend(ctrl.map(|ms| (LEAD_MS + ms + CTRL_HOLD_MS, Action::CtrlUp)));
    plan.extend(click.map(|ms| (LEAD_MS + ms, Action::Click)));
    plan.sort_by(|a, b| a.0.total_cmp(&b.0)); // stable: a notch goes before an action at the same time
    plan
}

fn bring_to_front(hwnd: HWND) -> bool {
    unsafe {
        if GetForegroundWindow() != hwnd {
            SetForegroundWindow(hwnd);
        }
        GetForegroundWindow() == hwnd
    }
}

fn run_injector(plan: Vec<(f64, Action)>, a: (POINT, usize), b: POINT, delta: i32, mark: usize, end: f64) {
    let (a, hwnd_a) = a;
    let _finish = Finish(hwnd_a);
    let mut left = false;
    for (t, action) in plan {
        if !wait_until(t) {
            return;
        }
        let at = now_ms();
        let mut log = LOG.lock().unwrap();
        match action {
            Action::Notch if left => log.notes.push("notch skipped: the pointer is already in window B"),
            Action::Notch => {
                unsafe { SetCursorPos(a.x, a.y) };
                let at = now_ms();
                send_mouse(MOUSEEVENTF_WHEEL, delta, mark);
                log.sends.push(at);
            }
            Action::Leave => {
                unsafe { SetCursorPos(b.x, b.y) };
                left = true;
                log.leave = Some(at);
            }
            Action::CtrlDown if !bring_to_front(hwnd_a as HWND) => {
                log.notes.push("ctrl skipped: could not bring the probe window to the foreground")
            }
            Action::CtrlDown => {
                // Press first, then mark it: whoever sees the mark sends the
                // only key-up, and a stop that came in between is caught here.
                send_ctrl(false);
                CTRL_DOWN.store(true, Ordering::SeqCst);
                if STOP.load(Ordering::SeqCst) {
                    release_ctrl();
                }
                log.ctrl_down = Some(now_ms());
            }
            Action::CtrlUp => {
                if CTRL_DOWN.load(Ordering::SeqCst) {
                    release_ctrl();
                    log.ctrl_up = Some(at);
                }
            }
            Action::Click => {
                unsafe { SetCursorPos(a.x, a.y) };
                let at = now_ms();
                send_mouse(MOUSEEVENTF_LEFTDOWN, 0, 0);
                send_mouse(MOUSEEVENTF_LEFTUP, 0, 0);
                log.click = Some(at);
            }
        }
    }
    // Listen until `end`, then until the scroll has been quiet for a moment
    // (at most 3 s more), so a long glide is never cut off and never lands in
    // the user's own window after the pointer is put back.
    if !wait_until(end) {
        return;
    }
    let last_event = || f64::from_bits(LAST_EVENT.load(Ordering::SeqCst));
    while now_ms() < end + 3000.0 && now_ms() - last_event() < QUIET_MS {
        if !wait_until(now_ms() + 20.0) {
            return;
        }
    }
}

/// Display refresh period in ms, a vblank time (ms since start) to align frames to, and the period's source.
/// DWM's period is used only while it matches the display mode: it drops when the desktop idles at a dynamic rate.
fn display_timing() -> (f64, Option<f64>, &'static str) {
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = size_of::<DEVMODEW>() as u16;
    let ok = unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut mode) } != 0;
    let hz = if ok && mode.dmDisplayFrequency > 1 { mode.dmDisplayFrequency as f64 } else { 60.0 };
    let mode_period = 1000.0 / hz;
    let mut info: DWM_TIMING_INFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<DWM_TIMING_INFO>() as u32;
    if unsafe { DwmGetCompositionTimingInfo(null_mut(), &mut info) } < 0 || info.qpcRefreshPeriod == 0 {
        return (mode_period, None, "display_settings");
    }
    let vblank = Some(qpc_ms(info.qpcVBlank as i64));
    let period = info.qpcRefreshPeriod as f64 / T0.get().expect("clock started").1;
    if (period / mode_period - 1.0).abs() < 0.02 {
        (period, vblank, "dwm")
    } else {
        (mode_period, vblank, "display_settings")
    }
}

fn create_window(class: &[u16], title: &str, x: i32) -> HWND {
    unsafe {
        CreateWindowExW(
            WS_EX_TOPMOST,
            class.as_ptr(),
            wide(title).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            x,
            200,
            480,
            320,
            null_mut(),
            null_mut(),
            GetModuleHandleW(std::ptr::null()),
            std::ptr::null(),
        )
    }
}

fn center(hwnd: HWND) -> POINT {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) };
    POINT { x: (rect.left + rect.right) / 2, y: (rect.top + rect.bottom) / 2 }
}

fn main() {
    let inject = arg("--inject", 0.0) as usize;
    let interval = arg("--interval", 600.0);
    let delta = arg("--delta", 120.0) as i32;
    let mark = if flag("--raw") { 0 } else { PROBE_MARK };
    let verbose = flag("--verbose");
    let (leave, ctrl, click) = (opt("--leave-after"), opt("--ctrl-after"), opt("--click-after"));
    let plan = schedule(inject, interval, leave, ctrl, click);
    let seconds = match plan.last() {
        Some((t, _)) => arg("--seconds", (t + 1000.0) / 1000.0),
        None => arg("--seconds", 10.0),
    };

    let mut freq = 0;
    unsafe { QueryPerformanceFrequency(&mut freq) };
    T0.set((qpc(), freq as f64 / 1000.0)).ok();
    let guard = StopGuard;
    let mut saved = POINT::default();
    let (a, b);
    unsafe {
        SetConsoleCtrlHandler(Some(on_console), 1);
        timeBeginPeriod(1);
        GetCursorPos(&mut saved);
        let class = wide("SilkScrollWheelProbe");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: GetModuleHandleW(std::ptr::null()),
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        a = create_window(&class, "SilkScroll wheel probe A - scroll here", 200);
        WINDOW_A.set(a);
        WINDOW_A_BITS.store(a as usize, Ordering::SeqCst);
        b = if leave.is_some() { create_window(&class, "SilkScroll wheel probe B", 696) } else { null_mut() };
        SetForegroundWindow(a);
    }

    let (a_bits, a_center, b_center) = (a as usize, center(a), center(b));
    let injector =
        std::thread::spawn(move || run_injector(plan, (a_center, a_bits), b_center, delta, mark, seconds * 1000.0));
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    drop(guard);
    injector.join().ok();
    unsafe {
        DestroyWindow(a);
        if !b.is_null() {
            DestroyWindow(b);
        }
        SetCursorPos(saved.x, saved.y);
        timeEndPeriod(1);
    }

    let events = EVENTS.take();
    let mut log = LOG.lock().unwrap();
    // Time the checks from when each action reached the probe, where it did.
    log.ctrl_down = CTRL_SEEN.get().or(log.ctrl_down);
    log.click = CLICK_SEEN.get().or(log.click);
    log.leave = LEAVE_SEEN.get().or(log.leave);
    if verbose {
        for e in &events {
            let window = if e.in_b { "B" } else { "A" };
            println!(
                "event t_ms={:.1} window={window} delta={} tag={} ctrl={}",
                e.t,
                e.delta,
                tag_name(e.tag),
                e.ctrl as u8
            );
        }
    }
    report(&events, &log, delta, interval, mark, display_timing());
}

fn tag_name(tag: usize) -> String {
    match tag {
        SILK_MARK => "SILK".into(),
        PROBE_MARK => "SILP".into(),
        0 => "none".into(),
        _ => format!("{tag:#x}"),
    }
}

fn report(events: &[Ev], log: &Log, delta: i32, interval: f64, mark: usize, display: (f64, Option<f64>, &str)) {
    let silk = |e: &&Ev| e.tag == SILK_MARK;
    let n = log.sends.len();
    println!("notches={n} delta={delta} interval_ms={interval} mark={} raw_total={}", tag_name(mark), n as i32 * delta);
    let total: i32 = events.iter().map(|e| e.delta).sum();
    let span = events.last().zip(events.first()).map_or(0.0, |(l, f)| l.t - f.t);
    let largest = events.iter().map(|e| e.delta.abs()).max().unwrap_or(0);
    let silk_count = events.iter().filter(silk).count();
    println!(
        "events={} total_delta={total} span_ms={span:.1} largest_abs_delta={largest} silk_events={silk_count} other_events={}",
        events.len(),
        events.len() - silk_count
    );
    // Gaps inside bursts. In a glide's slow tail (a unit or less per frame) a
    // frame without an event is expected, so gaps ending there don't count.
    let gaps: Vec<f64> = events
        .windows(2)
        .filter(|w| w[1].delta.abs() > 1)
        .map(|w| w[1].t - w[0].t)
        .filter(|&g| g < BURST_GAP_MS)
        .collect();
    match stats(&gaps) {
        Some(s) => println!(
            "intervals_ms n={} mean={:.3} sd={:.3} min={:.3} p95={:.3} max={:.3}",
            gaps.len(),
            s.mean,
            s.sd,
            s.min,
            s.p95,
            s.max
        ),
        None => println!("intervals_ms n=0"),
    }
    let (period, vblank, source) = display;
    let phase = vblank.or(events.first().map(|e| e.t)).unwrap_or(0.0);
    let (covered, empty) = frame_coverage(events, phase, period);
    println!("display period_ms={period:.4} source={source} frames_covered={covered} frames_empty={empty}");

    // A notch's units are the average delivered per notch, so overlapping and accelerated notches stay comparable.
    let unit = if n > 0 { (total * delta.signum()) as f64 / n as f64 } else { 0.0 };
    println!("unit_per_notch={unit:.1}");
    let ms = |t: Option<f64>| t.map_or("-".to_string(), |t| format!("{t:.1}"));
    for (k, &sent) in log.sends.iter().enumerate() {
        let next = log.sends.get(k + 1).copied().unwrap_or(f64::INFINITY);
        let own: Vec<&Ev> = events.iter().filter(|e| e.t >= sent && e.t < next).collect();
        let reach = |f: f64| time_to_units(events, (k as f64 + f) * unit, delta.signum()).map(|t| t - sent);
        let reach = |f: f64| if unit > 0.0 { reach(f) } else { None };
        let own_silk = own.iter().filter(|e| e.tag == SILK_MARK).count();
        println!(
            "notch={k} sent_ms={sent:.1} first_ms={} first_delta={} t50_ms={} t90_ms={} t100_ms={} events={} silk={own_silk} other={}",
            ms(own.first().map(|e| e.t - sent)),
            own.first().map_or("-".to_string(), |e| e.delta.to_string()),
            ms(reach(0.5)),
            ms(reach(0.9)),
            ms(reach(1.0)),
            own.len(),
            own.len() - own_silk
        );
    }

    if let Some(moved) = log.leave {
        let after = |in_b: bool| events.iter().filter(move |e| e.t >= moved && e.in_b == in_b);
        println!(
            "leave moved_ms={moved:.1} b_events_after={} b_silk_after={} a_events_after={} a_silk_after={}",
            after(true).count(),
            after(true).filter(silk).count(),
            after(false).count(),
            after(false).filter(silk).count()
        );
    }
    if let Some(down) = log.ctrl_down {
        let up = log.ctrl_up.unwrap_or(f64::INFINITY);
        let held: Vec<&Ev> = events.iter().filter(|e| e.tag == SILK_MARK && e.t >= down && e.t < up).collect();
        println!(
            "ctrl down_ms={down:.1} up_ms={} silk_while_down={} silk_with_mk_control={}",
            ms(log.ctrl_up),
            held.len(),
            events.iter().filter(|e| e.tag == SILK_MARK && e.ctrl).count()
        );
    }
    if let Some(at) = log.click {
        println!(
            "click at_ms={at:.1} silk_after={}",
            events.iter().filter(|e| e.tag == SILK_MARK && e.t >= at).count()
        );
    }
    for note in &log.notes {
        println!("note: {note}");
    }
}

struct Stats {
    mean: f64,
    sd: f64,
    min: f64,
    p95: f64,
    max: f64,
}

fn stats(v: &[f64]) -> Option<Stats> {
    if v.is_empty() {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let n = s.len() as f64;
    let mean = s.iter().sum::<f64>() / n;
    let sd = (s.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n).sqrt();
    let p95 = s[(n * 0.95).ceil() as usize - 1]; // nearest rank
    Some(Stats { mean, sd, min: s[0], p95, max: s[s.len() - 1] })
}

/// Arrival time of the event that brings the running total, in the scroll direction, to `units`.
fn time_to_units(events: &[Ev], units: f64, sign: i32) -> Option<f64> {
    let mut sum = 0;
    events
        .iter()
        .find(|e| {
            sum += e.delta * sign;
            sum as f64 >= units - 1e-6
        })
        .map(|e| e.t)
}

/// Display frames spanned by bursts of motion, and how many of those got no
/// event. A gap before a tail event (a unit or less) isn't a missed frame:
/// the glide is just moving less than a unit per frame there.
fn frame_coverage(events: &[Ev], phase: f64, period: f64) -> (i64, i64) {
    let frame = |t: f64| ((t - phase) / period).floor() as i64;
    let (mut covered, mut occupied) = (0, 0);
    for (i, e) in events.iter().enumerate() {
        let t = e.t;
        match i.checked_sub(1).map(|j| events[j].t) {
            Some(prev) if t - prev < BURST_GAP_MS && e.delta.abs() > 1 => {
                covered += frame(t) - frame(prev);
                occupied += (frame(t) != frame(prev)) as i64;
            }
            Some(prev) if t - prev < BURST_GAP_MS => {
                let new_frame = (frame(t) != frame(prev)) as i64;
                covered += new_frame;
                occupied += new_frame;
            }
            _ => {
                covered += 1;
                occupied += 1;
            }
        }
    }
    (covered, covered - occupied)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t: f64, delta: i32) -> Ev {
        Ev { t, delta, tag: SILK_MARK, ctrl: false, in_b: false }
    }

    #[test]
    fn stats_of_one_to_twenty() {
        let v: Vec<f64> = (1..=20).rev().map(f64::from).collect();
        let s = stats(&v).unwrap();
        assert_eq!((s.mean, s.min, s.p95, s.max), (10.5, 1.0, 19.0, 20.0));
        assert!((s.sd - 5.766).abs() < 1e-3);
        assert!(stats(&[]).is_none());
    }

    #[test]
    fn units_reached_on_running_total() {
        // Two overlapping notches of 120 down: the second notch's 50% is 180 units in total.
        let events = [ev(10.0, -60), ev(20.0, -60), ev(30.0, -100), ev(40.0, -20)];
        assert_eq!(time_to_units(&events, 60.0, -1), Some(10.0));
        assert_eq!(time_to_units(&events, 180.0, -1), Some(30.0));
        assert_eq!(time_to_units(&events, 240.0, -1), Some(40.0));
        assert_eq!(time_to_units(&events, 241.0, -1), None);
    }

    #[test]
    fn frames_with_no_event_inside_a_burst() {
        // Frames 0, 1 and 3 have events, frame 2 none; the event at 200 ms is a burst of its own.
        let events = [ev(0.5, 5), ev(7.5, 5), ev(8.0, 5), ev(21.5, 5), ev(200.0, 5)];
        assert_eq!(frame_coverage(&events, 0.0, 7.0), (5, 1));
        assert_eq!(frame_coverage(&[], 0.0, 7.0), (0, 0));
        // In a slow tail, a unit every other frame is not a missed frame.
        let tail = [ev(0.5, 5), ev(7.5, 2), ev(21.5, 1), ev(35.5, 1)];
        assert_eq!(frame_coverage(&tail, 0.0, 7.0), (4, 0));
    }

    #[test]
    fn schedule_orders_actions_from_the_first_notch() {
        let plan = schedule(2, 100.0, Some(100.0), Some(50.0), None);
        let actions: Vec<Action> = plan.iter().map(|p| p.1).collect();
        assert_eq!(actions, [Action::Notch, Action::CtrlDown, Action::Notch, Action::Leave, Action::CtrlUp]);
        assert_eq!(plan[4].0, LEAD_MS + 200.0);
    }
}
