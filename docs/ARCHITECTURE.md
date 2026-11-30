# SilkScroll architecture

This document explains how SilkScroll works internally, for contributors who want to change the engine. For a
shorter overview, see [How it works](../README.md#how-it-works) in the README.

## Design goals

1. **Never make the mouse feel worse.** The hook sits in the path of every mouse event on the desktop, so it must
   be fast and must fail open: when in doubt, let the original event through.
2. **Exact distances.** A notch must travel exactly as far as configured, however it is split into frames.
3. **No surprises for other software.** Pass through anything that isn't plain wheel scrolling: zoom shortcuts,
   touchpads, games, apps that can't receive injected input.
4. **Small and dependency-light.** Plain Win32 through `windows-sys`, `serde` and `serde_json` for the config, nothing else at
   runtime.

## Processes

`silkscroll.exe` runs in one of two modes:

| Mode | Started by | Single-instance mutex | Window class |
|---|---|---|---|
| Engine (no arguments) | the user, or the Run key at sign-in | `Local\SilkScroll.Engine` | `SilkScroll.Tray` (hidden) |
| Settings (`--settings`) | the tray, or a second launch of the engine | `Local\SilkScroll.Settings` | `SilkScroll.Settings` |

- Launching the engine while the **same exe** is already running opens the settings window instead (`main.rs`).
- Launching the engine while a **different exe** is running (an older version in another folder, or a download
  saved under another name) replaces it: the new process closes the old engine and settings window, waits for
  them to exit, then takes over (`instance::engine_is_other_copy`, `instance::quit_all`).
- Opening the settings while the engine isn't running starts the engine (`settings::run`).
- `--quit` posts `WM_APP_QUIT` to the hidden tray window, closes the settings window and waits until both have
  exited. The installer does the same from its own code (`StopSilkScroll` in `installer/silkscroll.iss`) before it
  replaces or removes the exe.

The settings UI runs as a separate process so it can never stall the hook thread, and a crash in the UI can't
take scrolling down with it.

## Engine threads

| Thread | Priority | Job |
|---|---|---|
| main | normal | Hidden tray window: tray icon, menu, config polling, hook watchdog, last-scroll status |
| `mouse-hook` | time critical | Owns the `WH_MOUSE_LL` hook and pumps its message loop |
| `animator` | highest | Turns commands into frames of `SendInput` |

### The hook (`engine.rs`)

`hook_proc` runs for every mouse event system-wide. It counts every call (`engine::hook_calls`, used by the
watchdog), sends a stop to the animator on every button press (even when nothing seems to move, so a click can't
be overtaken by a notch still in the channel), and otherwise only reacts to
`WM_MOUSEWHEEL` and `WM_MOUSEHWHEEL`. `intercept` first drops what isn't a real wheel:

- SilkScroll's own replayed events (`dwExtraInfo` = `0x5349_4C4B`, "SILK") and pen or touch input (signature
  `0xFF515700` in `dwExtraInfo`).
- Wheel events another program injected (`LLMHF_INJECTED` or `LLMHF_LOWER_IL_INJECTED`): scripts, remappers and
  remote tools already scroll exactly what they mean to (recorded as `Reason::Injected`). The wheel probe's notches
  (`PROBE_MARK`, "SILP") and, with `smooth_injected_input`, all injected input are treated like a real wheel.

`decide` then applies the pass-through rules in order, cheapest first, and records the outcome (an
`engine::Reason`) and the target process for the tray menu (`engine::last_scroll`):

1. SilkScroll switched off.
2. *Ignore touchpad* is on and the event belongs to a touchpad or high-resolution wheel: its delta isn't a
   multiple of 120, or it's a whole notch within 500 ms of one that wasn't.
3. Ctrl, Alt or a Win key, or a mouse button, held: zoom, shortcuts and gestures such as switching tabs with a
   button held.
4. No target window, or the window is hung (`IsHungAppWindow`). The target is the window under the pointer, or the
   focused window when *Scroll inactive windows when I hover over them* is off (`SPI_GETMOUSEWHEELROUTING`).
5. The target process can't receive our input. With UIPI (User Interface Privilege Isolation), a non-elevated
   process can't send input to an elevated one, and `SendInput` fails silently, so swallowing the event would make
   the wheel go dead. `target::app_info` checks the token elevation of both processes. Store apps are identified by
   the process behind their `ApplicationFrameWindow` (`target::app_pid`).
6. The wheel goes to a control that scrolls in whole lines or steps per message, or animates the wheel itself
   (`target::step_control`: `Edit`, `ListBox`, `ComboBox`, `ComboLBox`, rich-edit, Scintilla, spin boxes, sliders,
   menus,
   matched on both the class name and `RealGetWindowClassW`, so WinForms and Delphi variants count). Small events
   only make those scroll later and choppier, so this applies to every app.
7. Unless the user made a profile for the app: a remote desktop, remote control, streaming or VM client
   (`PASS_THROUGH_APPS`), or WPF content (`target::wpf`: the window that gets the wheel is an `HwndWrapper[...]`),
   which moves a fixed 48 px per message and would jump far too far.
8. *Skip fullscreen apps* is on and the target is a game: an app that has confined the pointer to its own window
   (`GetClipCursor`, always), or, unless the app has a profile, a borderless window covering its whole monitor
   (browsers in F11 excepted) or an exe in a Steam or Xbox games folder.
9. The app's profile (or the defaults) is disabled, horizontal smoothing is off for a horizontal event, or Shift is
   held on a vertical wheel and the profile's *Shift for horizontal* is off: apps scroll sideways on Shift + wheel
   themselves, and a smoothed copy would stop short when Shift is let go.

If none applies, the hook converts the delta into wheel units (`animator::units_for`), applies
*Shift for horizontal* and *Reverse direction*, sends a `Command::Scroll` (with the time of the notch on the
engine's clock, the target window and the Shift state) to the animator and returns `1` to swallow the event.

Process lookups (`OpenProcess`, `QueryFullProcessImageNameW`, token query) are cached per PID for five seconds in
`target::AppCache`, so a burst of wheel events costs one lookup.

The hook body runs inside `catch_unwind`: a panic must never unwind across the `extern "system"` boundary, and if
anything goes wrong the event is simply passed through.

**Watchdog.** Windows silently removes a low-level hook whose callback once exceeds `LowLevelHooksTimeout`, for
example while the PC is swapping heavily or waking from hibernation. There is no notification, so the tray checks
every 500 ms whether the pointer moved while `hook_calls` stayed the same; two such polls in a row mean the hook is
gone, and the hook thread installs a new one (before removing the old handle, so nothing slips through). If the
hook still doesn't run after that (the pointer is being moved with `SetCursorPos`, which no hook sees), the number
of polls needed doubles each time, up to 64, until the hook runs again. It also re-installs the hook after
`WTS_SESSION_UNLOCK` and `PBT_APMRESUMEAUTOMATIC`, and once more two seconds later.

### The animator (`animator.rs`, `engine.rs`)

The animator thread sleeps on the command channel while nothing is moving, so it uses no CPU when idle. While a
glide is active it runs one frame per refresh of the monitor under the pointer (60–360 Hz from
`EnumDisplaySettingsW`, with 59.94 Hz and the other NTSC rates corrected), on fixed deadlines and a
high-resolution waitable timer. Deadlines don't drift with the time spent per frame, and a late wake runs at once
instead of sending a burst. The first frame goes out as soon as a notch arrives. Motion is sampled at the
deadline, so the steps stay even when the timer is a little late, and one frame ahead, because apps show what
they receive now on their next frame.

Each axis has an `AxisAnimator` holding at most one **glide**:

```text
glide = { distance, released, start_ms, duration_ms, easing, shape }
```

On every frame:

```text
moved    = carry + distance * easing(t) - released      t = clamp((now - start) / duration, 0, 1)
released = distance * easing(t)
emit     = trunc(moved)        (round(moved) once the glide has landed)
carry    = moved - emit        (kept for the next notch in the same direction)
```

`inject` splits a frame's units into events of at most 32,640 (272 notches), because apps read the wheel delta
as a 16-bit number.

A notch in the same direction **folds** the glide in flight into a new one that starts at the notch's own time:
whatever the old glide had moved but not yet injected stays in `carry`, its remaining distance is added to the new
notch, and if starting the new glide at the full `animation_time_ms` would be slower than the motion on screen
right now, the new glide is shortened until its starting speed matches. Scrolling therefore never stalls or surges
when another notch arrives. Carrying the fraction, and rounding only at the very end, guarantees the injected
deltas add up to the exact distance; the unit tests check this for every curve, odd notch timings and frame rates.

Before each frame the animator stops everything if the rest of the glide would do something else than scroll the
window it started in: Ctrl, Alt or Win is down (the injected events would zoom or trigger shortcuts), Shift changed
while a vertical glide runs (they would turn sideways), or the wheel would now go to another top-level window, or
to a fixed-step control or WPF content inside it. A notch for another window, or with Shift pressed or released,
starts fresh, and every mouse click sends a stop.

**Acceleration.** The gap between notches comes from the hook's timestamps, divided by the notches the event
carries (so an eighth of a notch every 8 ms counts as 64 ms per notch), floored at 10 ms, and the average of the
last three gaps sets the factor when it is below `acceleration_delta_ms`:

```text
factor = clamp((1 + acceleration_delta_ms / gap) / 2, 1, acceleration_max)
```

The factor is 1 at the edge of the window, 1.5 when notches come twice as fast and 2 at three times as fast, capped
by `acceleration_max`. A gap at or above the window starts the average over.

**Direction change.** A notch in the opposite direction clears the axis, so reversing the wheel stops at once
instead of fighting the momentum.

**Units.** Windows reports 120 units per notch. Step size is expressed in "browser pixels", where 100 px is one
notch, so `units = notches * step_size_px * 1.2`.

### Easing (`easing.rs`)

All curves map `t` in `[0, 1]` to `[0, 1]`, start at 0, end at exactly 1 and never decrease (tested).

- **Ease-out:** `1 - (1 - t)^n`, where `n` is the profile's tail-to-head ratio (1.5–10, default 3). It starts at
  `n` times the average speed, so a notch moves on the first frame, and slows to zero at the end. Config files
  from 0.4 and older that say `pulse` load as this curve.
- **Linear:** `t`.

`Easing::velocity` is the slope of each curve; the fold uses it to keep the speed continuous.

## Configuration and reloads (`config.rs`)

- `Config` and `Profile` derive serde with `#[serde(default)]`, so missing keys fall back to defaults and older
  config files keep working when settings are added.
- `sanitized()` clamps every number into the `LIMITS_*` ranges and lowercases app keys. This runs on every load,
  so a hand-edited file can't produce a runaway scroll.
- `save()` writes `config.json.<pid>.tmp` and renames it over `config.json`, so readers never see a half-written
  file and the engine and the settings window never share a temp file.
- `read()` returns an error for a missing, unreadable (`Io`) or invalid file and changes nothing. UTF-8 with or
  without a byte-order mark and UTF-16 with one are accepted. Live reloads use it: if the user is halfway through
  saving the file from an editor, the running settings stay until the next valid save, and a file that is locked
  for a moment is read again on the next poll.
- `load()` is used by the engine at startup and says where its config came from (`Loaded`). It retries briefly.
  A file that is really invalid is moved to `config.bad-<unix seconds>.json` (never over an older copy) by
  `quarantine()`, defaults are saved, and the tray shows a notification naming the copy. A file it can't read
  (a sharing violation, say), or a broken file it can't move aside, is `Unread`: the tray runs on defaults in
  memory, saves nothing, leaves *Start with Windows* alone and keeps reading the file on its 500 ms poll until it
  can.
- The settings window reads the file before it opens. For a broken file it asks whether to reset it (through
  `quarantine()`, so a copy is kept); for a locked one it says so and doesn't open. It never saves over a file it
  couldn't read, and retries a save that failed.
- **Upgrades.** `config_version` records the file format. A file from an older version (missing or lower
  `config_version`) whose default profile still equals one of the `PREVIOUS_DEFAULTS` was never customized, so
  its defaults are replaced with the current ones. Customized defaults and app profiles are left alone. `load()`
  saves the upgraded file once.

Flow of a change made in the settings window:

```mermaid
sequenceDiagram
    participant UI as Settings window
    participant F as config.json
    participant T as Engine tray thread
    participant H as Hook thread
    UI->>UI: edit value (debounced 250 ms)
    UI->>F: atomic save
    UI->>T: WM_APP_RELOAD
    T->>F: read()
    T->>H: engine::set_config (RwLock swap)
    Note over H: next wheel event uses the new profile
```

Changes made from the tray menu go the other way: the tray saves the file, and the settings window, which checks
the file's modification time every second, reloads its controls. If the file changed between the window's last
look and its next save, the window re-reads it and applies only what was edited in the window since
(`settings::merge_edits`), so a tray change made a moment earlier is kept.

## Settings window (`settings.rs`)

- Plain Win32 controls (`LISTBOX`, `BUTTON`, `EDIT`, `STATIC`) with the common controls v6 manifest, so they get
  the native Windows look.
- Laid out on a 96-DPI grid and scaled by `GetDpiForWindow`. On `WM_DPICHANGED`, fonts are recreated and every
  control is repositioned.
- The app list is owner-drawn (`LBS_OWNERDRAWFIXED`) to show each app's icon (`SHGetFileInfoW`) and to grey out
  disabled apps.
- Window state lives in a `thread_local! RefCell`. Win32 often sends notifications synchronously while we are
  changing a control (for example `EN_CHANGE` from `SetWindowTextW`). `with_state` uses `try_borrow_mut`, so those
  re-entrant notifications are skipped instead of panicking. Code that shows a dialog or a menu (which pump
  messages) never holds the borrow.

## Adding a feature: where things go

| Change | Files |
|---|---|
| New per-app setting | `config.rs` (field, default, limits, test) → `engine.rs` (use it) → `settings.rs` (control + tooltip) → README settings table |
| New global setting | as above, plus a `keep(...)` line in `settings::merge_edits`, or a save from the settings window can revert it |
| New or changed preset | `presets.rs` (entry + tests; the first preset must equal `Profile::default()`) → README presets table |
| New pass-through rule | `engine.rs::decide` (and `target.rs` if it needs window or process info), with a `Reason` for the tray menu |
| New easing curve | `easing.rs` (variant + tests) → mention in README |
| Tray menu item | `tray.rs` (`build_menu`, `on_menu`) |
