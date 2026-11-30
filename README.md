# SilkScroll

[![CI](https://github.com/Amitk2108/silkscroll/actions/workflows/ci.yml/badge.svg)](https://github.com/Amitk2108/silkscroll/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/Amitk2108/silkscroll)](https://github.com/Amitk2108/silkscroll/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/Amitk2108/silkscroll/total)](https://github.com/Amitk2108/silkscroll/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
![Platform: Windows 10/11](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D6)

**Smooth scrolling for every Windows app.** SilkScroll turns each notch of your mouse wheel into a short, eased
glide, in your browser, editor, File Explorer, Office and almost everything else, with optional per-app tuning.

Free and open source (MIT). One small `.exe` (an installer is optional), no runtime, no telemetry, no network
access.

![SilkScroll settings window](docs/settings-window.png)

---

## Contents

- [Features](#features)
- [Install](#install)
- [Using SilkScroll](#using-silkscroll)
- [Presets](#presets)
- [Settings reference](#settings-reference)
- [How it works](#how-it-works)
- [Configuration file](#configuration-file)
- [Build from source](#build-from-source)
- [Project layout](#project-layout)
- [Troubleshooting](#troubleshooting)
- [Uninstall](#uninstall)
- [Contributing](#contributing)
- [License and credits](#license-and-credits)

## Features

- **Smooth, eased scrolling** for vertical and horizontal wheels, animated at the refresh rate of the monitor
  you're scrolling on. Each notch starts moving at once and slows down gently; notches that come in while the
  page is still gliding join the glide instead of stuttering.
- **Acceleration:** spin the wheel quickly to cover long pages faster, up to a limit you choose.
- **Five presets** (Default, Extra smooth, Responsive, Precise, Fast scroll) to change the feel in one click.
- **Per-app profiles:** give any app its own step size, speed and easing, or switch smoothing off just for it.
- **Tray menu shortcuts:** *Disable for <current app>* and *Disable for All Apps* in one click.
- **Shift + wheel scrolls sideways**, even in apps that don't support it themselves (optional).
- **Reverse wheel direction** (optional).
- **Leaves alone what it should:** touchpads and high-resolution wheels, Ctrl/Alt/Win/Shift + wheel (zoom and
  shortcuts), frozen windows, apps running as administrator, fullscreen and mouse-captured games, controls that
  scroll in fixed steps (text boxes such as Notepad and Notepad++, lists, drop-down boxes, spin boxes, menus), WPF apps,
  remote desktop and VM windows, and wheel input sent by other programs.
- **Never scrolls the wrong thing:** a glide stops the moment you press Ctrl, Alt or Win (or Shift during vertical
  scrolling), click, or move the pointer to another app's window or onto a list, text box or similar control, so
  the rest of it can't turn into a zoom or scroll something else.
- **Explains itself:** the tray menu shows what happened to your last scroll, for example that an app runs as
  administrator and can't be smoothed.
- **Recovers by itself** when Windows drops its mouse hook (after sleep, hibernation or heavy load), within
  about a second.
- **Start with Windows** without an installer.
- **Native and light:** standard Windows controls, per-monitor DPI aware, about 1 MB on disk and around 10 MB of
  memory, with no CPU use while you aren't scrolling.

## Install

### Installer (recommended)

1. Download **[SilkScroll-Setup.exe](https://github.com/Amitk2108/silkscroll/releases/latest/download/SilkScroll-Setup.exe)**
   from the [latest release](https://github.com/Amitk2108/silkscroll/releases/latest). Every update is published
   there automatically.
2. Run it: accept the license, choose where to install (default `%LOCALAPPDATA%\Programs\SilkScroll`, no
   administrator rights needed), optionally add a desktop shortcut, and click **Install**.
3. SilkScroll starts when setup finishes. The settings window opens the first time, and a tray icon appears.
   SilkScroll starts with Windows by default; untick **Start with Windows** if you'd rather start it yourself.

**Updating:** download the new `SilkScroll-Setup.exe` and run it. It closes the running SilkScroll, replaces it in
the same folder, keeps your settings and starts the new version. There is never more than one installed copy.

### Portable

Prefer no installation? Download
**[silkscroll.exe](https://github.com/Amitk2108/silkscroll/releases/latest/download/silkscroll.exe)**, put it in a
permanent folder and run it. Starting a `silkscroll.exe` from a different folder (newer or older) automatically
closes the copy that is running and takes over, and *Start with Windows* always points at the copy you started last. Delete old copies you no longer
need.

Windows SmartScreen may warn about an unrecognized app because release builds are not code-signed. Choose
**More info → Run anyway**, or [build it yourself](#build-from-source).

> Running another smooth-scrolling tool at the same time (for example a mouse vendor's "smooth scrolling" option
> or another scrolling utility) makes the two fight over the same wheel events. Turn the other one off first.

### Requirements

- Windows 10 or Windows 11 (64-bit).
- No administrator rights needed.

## Using SilkScroll

| Action | What happens |
|---|---|
| Run `silkscroll.exe` | Starts SilkScroll in the tray. If it is already running, opens the settings window. |
| Left-click the tray icon | Opens the settings window. |
| Right-click the tray icon | Opens the menu (below). |

**Tray menu**

| Item | Effect |
|---|---|
| *Last scroll in app.exe: ...* | Greyed status line: what SilkScroll did with your most recent scroll and why, for example *smoothed* or *runs as administrator; Windows blocks smoothing*. |
| **Settings** | Opens the settings window. |
| **Disable for *app.exe*** | Turns smoothing off (or back on) for the app you were last using. |
| **Disable for All Apps** | Master switch. The tray icon turns grey while SilkScroll is off. |
| **Preset (all apps)** | Switches the default profile to one of the [presets](#presets). |
| **Start with Windows** | Adds or removes SilkScroll from your sign-in startup apps. |
| **Open Settings Folder** | Opens `%APPDATA%\SilkScroll`. |
| **About SilkScroll** / **Exit** | Version info / quit SilkScroll. |

**Settings window**

- The list on the left holds **Default (All Applications)** and one entry per app with its own profile. Apps
  that are switched off are shown greyed out with *(off)*.
- **+** adds an app, either from a list of apps that currently have a window open or by browsing for its
  `.exe`. A new app starts as a copy of the defaults. **–** removes the selected app's profile, so it follows the
  defaults again. **Reset All** resets every value of the selected profile.
- The **⟲** button next to each value resets just that value: to the factory default for the default profile, or
  to the current default for an app profile.
- Hover over any setting for an explanation.
- While SilkScroll is turned off (*Disable for All Apps* in the tray), the window says so and offers a
  **Turn on** button.
- There is no Save button: every change is saved and applied immediately.

**Command line**

```text
silkscroll.exe              start (or open settings if already running)
silkscroll.exe --settings   open the settings window
silkscroll.exe --quit       close every running SilkScroll and wait until it has exited
```

## Presets

Pick a ready-made scroll style from the **Preset** drop-down in the settings window (or from the tray menu for
all apps). A preset fills in the five values below; you can still change any of them, and the drop-down then
shows **Custom**. Presets work per app too: select an app in the list and choose a preset for it.

| Preset | Step size | Animation time | Acceleration delta | Acceleration max | Tail to head | Feel |
|---|---|---|---|---|---|---|
| **Default** | 120 | 360 | 70 | 3 | 3 | Balanced smoothness for everyday use |
| **Extra smooth** | 120 | 600 | 70 | 3 | 3 | A longer, silkier glide after every notch |
| **Responsive** | 120 | 200 | 50 | 3 | 2 | Short and snappy; stops almost as soon as the wheel does |
| **Precise** | 60 | 250 | 50 | 2 | 3 | Small steps for code, spreadsheets and design tools |
| **Fast scroll** | 240 | 400 | 80 | 6 | 3 | Big steps and strong acceleration for long pages |

Every preset uses the ease-out curve; *Tail to head* sets how front-loaded it is. Switches such as *Enable*,
*Horizontal smoothing* and *Reverse wheel direction* are not changed by a preset.

## Settings reference

Per-profile settings (the defaults, and each app's own copy):

| Setting | Config key | Default | Range | Meaning |
|---|---|---|---|---|
| Enable | `enabled` | on | | Smooth scrolling for this profile. |
| Step size [px] | `step_size_px` | 120 | 10 – 1000 | Distance of one notch. 100 is one normal notch in a browser, so the default scrolls a little further per notch. |
| Animation time [ms] | `animation_time_ms` | 360 | 50 – 2000 | How long each notch keeps gliding. |
| Acceleration delta [ms] | `acceleration_delta_ms` | 70 | 0 – 500 | Notches arriving closer together than this speed scrolling up. 0 turns acceleration off. |
| Acceleration max [x] | `acceleration_max` | 3 | 1 – 20 | Upper limit for that speed-up, as a multiple of the step size. 1 turns it off. |
| Animation easing | `easing` | `ease_out` | `ease_out`, `linear` | The shape of the glide: full speed at once, then a gentle stop, or a constant speed. Files from 0.4 and older that say `pulse` load as `ease_out`. |
| Tail to head ratio [x] | `tail_to_head_ratio` | 3 | 1.5 – 10 | Ease-out only: how front-loaded each glide is. Higher values cover most of the distance right away and fade out more gently; 3 is a classic ease-out. |
| Horizontal smoothing | `horizontal_smoothing` | on | | Also smooth tilt-wheel and horizontal-wheel scrolling. |
| Shift + wheel scrolls horizontally | `shift_for_horizontal` | off | | Turn Shift + wheel into smoothed sideways scrolling, even in apps that don't scroll sideways themselves. Off, Shift + wheel passes through unchanged. |
| Reverse wheel direction | `reverse_direction` | off | | Up becomes down, left becomes right. |

Global settings:

| Setting | Config key | Default | Meaning |
|---|---|---|---|
| Disable for All Apps (tray) | `enabled` | on | Master switch. |
| Start with Windows | `start_with_windows` | on | Run at sign-in (adds a value under `HKCU\...\CurrentVersion\Run`). Off by default in debug builds. |
| Show tray icon | `show_tray_icon` | on | When hidden, run `silkscroll.exe` again to reach the settings. |
| Ignore touchpad | `ignore_touchpad` | on | Leave touchpads and free-spinning high-resolution wheels alone; they already scroll smoothly. |
| Skip fullscreen apps (games) | `skip_fullscreen_apps` | on | Don't smooth games: borderless fullscreen windows (browsers in F11 excepted), apps that have captured the pointer, and games installed by Steam or the Xbox app. A profile for the app overrides all but a captured pointer. |
| (config file only) | `smooth_injected_input` | off | Also smooth wheel events that other programs inject (AutoHotkey, remappers, remote-control tools). Off, they get through unchanged. |

## How it works

### The path of one wheel notch

```mermaid
flowchart LR
    W([Wheel notch]) --> H{Low-level<br/>mouse hook}
    H -- "tagged as ours" --> APP([Target app])
    H -- "pass through:<br/>Ctrl/Alt/Win held, touchpad, other programs,<br/>admin, frozen, fixed-step or fullscreen window,<br/>app or SilkScroll switched off" --> APP
    H -- "smooth it:<br/>swallow the event" --> CH[(Command<br/>channel)]
    CH --> AN[Animator thread]
    AN -- "SendInput every frame:<br/>small wheel events,<br/>tagged as ours" --> H
```

1. **Catch.** A `WH_MOUSE_LL` hook (`src/engine.rs`) sees every wheel event on the desktop before any app does.
2. **Decide.** For each event the hook looks at the window that will receive the wheel and its process
   (`src/target.rs`), then picks that app's profile, or the defaults, from the config. It lets the event through
   untouched when any of the pass-through rules above applies, and remembers why for the tray menu.
3. **Swallow and queue.** Otherwise the hook returns `1`, so the app never sees the original notch, and sends the
   distance to the animator thread.
4. **Animate.** The animator (`src/animator.rs`) turns each notch into a *glide*: a distance released over
   `animation_time_ms` along the easing curve (`src/easing.rs`). A notch that arrives while the glide is still
   running joins it without slowing it down, notches that arrive quickly are multiplied by the acceleration
   factor, and turning the wheel the other way cancels the glide in flight.
5. **Replay.** Once per frame of the monitor under the pointer the animator injects the wheel units the glide
   moved, with `SendInput`. Fractions are carried to the next frame, so a notch always adds up to exactly its
   distance. Injected events carry a marker (`dwExtraInfo = "SILK"`), so the hook lets them through. If you
   press Ctrl, Alt or Win (or Shift during vertical scrolling), click, or move to another app's window or onto a
   list, text box or similar control, the rest of the glide is dropped.

Apps that follow Windows' guidelines for high-resolution wheels (browsers, Electron apps such as VS Code, Discord
and Slack, and most modern software) scroll smoothly with these small deltas. Views that scroll in whole lines or
rows (File Explorer's folder views, Excel) still move in steps, only spread over the glide. Controls that move in
fixed steps per wheel message (text boxes such as Notepad and Notepad++, list boxes, spin boxes, menus) and WPF
apps get the original notches. Other old apps that treat every wheel message as a full notch may scroll too
fast; switch SilkScroll off for those apps with a profile or from the tray.

### Processes and threads

```mermaid
flowchart TB
    subgraph engine["silkscroll.exe: engine"]
        TRAY["Main thread<br/>tray icon, menu, config reloads"]
        HOOK["Hook thread<br/>(time-critical priority)"]
        ANIM["Animator thread<br/>(high priority)"]
        TRAY -- "set_config" --> HOOK
        HOOK -- "commands" --> ANIM
    end
    subgraph settings["silkscroll.exe --settings"]
        UI["Settings window"]
    end
    CFG[("config.json")]
    UI -- "atomic save" --> CFG
    UI -- "reload message" --> TRAY
    TRAY -- "read on change" --> CFG
```

- The engine and the settings window are the **same exe** in two modes, kept to one instance each by named
  mutexes (`src/instance.rs`). The settings window runs as a separate process, so the hook thread is never slowed
  down by UI work.
- The **config file is the only thing they share.** The settings window writes it atomically (temp file +
  rename), then pings the engine's tray window, which reloads it. The engine also checks the file's modification
  time every 500 ms, so edits made by hand are picked up too.
- Windows silently removes a low-level hook that ever answers too slowly. The engine notices when the pointer
  moves but its hook doesn't run, and re-installs the hook within about a second; it also re-installs it after
  the session is unlocked or the PC resumes.

For the details (the glide math, the acceleration formula, why some windows are skipped), see
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Configuration file

Settings live in `%APPDATA%\SilkScroll\config.json`. You normally change them in the settings window, but the
file is plain JSON and safe to edit by hand: missing keys use their defaults, out-of-range values are clamped,
and a running SilkScroll picks up the change within half a second. Save it as UTF-8 (with or without a BOM) or
as UTF-16 with a BOM, which Windows PowerShell 5.1 writes. If the file can't be parsed at startup, it is kept as
`config.bad-<time>.json`, SilkScroll starts with the defaults and a notification tells you so. If another
program has the file locked at startup, SilkScroll runs on the defaults without saving anything and switches to
your settings as soon as the file can be read. The settings window never saves over a file it can't read: for a
broken file it offers to reset it, keeping a copy.

When a new version changes the default settings, your settings are upgraded automatically if you never changed
the defaults; if you did, your values are kept. App profiles are never changed.

```json
{
  "enabled": true,
  "start_with_windows": true,
  "show_tray_icon": true,
  "ignore_touchpad": true,
  "skip_fullscreen_apps": true,
  "smooth_injected_input": false,
  "defaults": {
    "enabled": true,
    "step_size_px": 120.0,
    "animation_time_ms": 360.0,
    "acceleration_delta_ms": 70.0,
    "acceleration_max": 3.0,
    "easing": "ease_out",
    "tail_to_head_ratio": 3.0,
    "horizontal_smoothing": true,
    "shift_for_horizontal": false,
    "reverse_direction": false
  },
  "apps": {
    "code.exe": { "step_size_px": 80.0, "animation_time_ms": 300.0 },
    "javaw.exe": { "enabled": false }
  },
  "app_paths": {
    "code.exe": "C:\\Users\\you\\AppData\\Local\\Programs\\Microsoft VS Code\\Code.exe"
  }
}
```

App keys are lowercase exe file names. `app_paths` is only used to show each app's icon in the settings window.
Keys missing from an app's entry take the factory defaults shown above, not the values in your `defaults`
section; copy any you want to keep.

## Build from source

### Prerequisites

| Tool | Why | Get it |
|---|---|---|
| Windows 10/11, 64-bit | SilkScroll uses Win32 APIs only | |
| Rust 1.85 or newer (MSVC toolchain) | compiler | [rustup.rs](https://rustup.rs), then `rustup default stable-x86_64-pc-windows-msvc` |
| Visual Studio Build Tools 2019 or newer with **Desktop development with C++** | the MSVC linker (`link.exe`) and the Windows SDK, whose `rc.exe` embeds the icon and manifest | [visualstudio.microsoft.com/downloads](https://visualstudio.microsoft.com/downloads/) → *Build Tools for Visual Studio* |
| Git | to clone | [git-scm.com](https://git-scm.com) |

### Build

```powershell
git clone https://github.com/Amitk2108/silkscroll.git
cd silkscroll
cargo build --release
```

The app is written to `target\release\silkscroll.exe`. It is self-contained; copy it anywhere.

To build the installer as well, install [Inno Setup](https://jrsoftware.org/isinfo.php) 6.3 or newer
(`winget install JRSoftware.InnoSetup`) and run:

```powershell
./installer/build.ps1      # writes dist\SilkScroll-Setup.exe
```

### Check your changes

These are the same checks CI runs on every pull request:

```powershell
cargo fmt --check                          # formatting
cargo clippy --all-targets -- -D warnings  # lints, warnings are errors
cargo test                                 # unit tests (scroll math, easing, config, engine and tray rules)
cargo test --example wheel_probe           # the probe's own tests
```

### See the smoothing for yourself: the wheel probe

`examples/wheel_probe.rs` opens a small window that timestamps every wheel event it receives. It can also
simulate wheel notches for you (it moves the mouse pointer into its window to do so) and check the safety rules:

```powershell
cargo run --release --example wheel_probe -- --inject 1
cargo run --release --example wheel_probe -- --inject 10 --interval 100      # steady scrolling
cargo run --release --example wheel_probe -- --inject 1 --raw                # like another program's input
cargo run --release --example wheel_probe -- --inject 1 --ctrl-after 100     # also --leave-after, --click-after
```

| SilkScroll | Typical output for `--inject 1` |
|---|---|
| not running, or with `--raw` | `events=1 total_delta=120` (one plain notch) |
| running, default settings | about 20 (60 Hz) to 40 (144 Hz) small events adding up to `total_delta=144` over about 0.36 s (step size 120 is 1.2 plain notches), the first one a millisecond or two after the notch |

It also prints the gaps between events, how many display frames got no update, and for each notch when the
first event arrived and when 50, 90 and 100% of it had. The safety checks report `0` SilkScroll events after
the Ctrl press, the click or the move to a second window. After a click or the Ctrl press it sometimes reports `1`:
a frame that was already on its way through Windows when the key or button went down. That is a few wheel units,
which apps that add up deltas to whole notches (browsers among them) ignore. Without `--inject` the probe just listens for 10
seconds while you scroll over it yourself. Its own tests run with `cargo test --example wheel_probe`.

## Project layout

```text
silkscroll/
├── src/
│   ├── main.rs        entry point: engine, --settings or --quit
│   ├── engine.rs      low-level mouse hook, animator thread, SendInput
│   ├── animator.rs    glide math and acceleration (pure Rust, unit tested)
│   ├── easing.rs      easing curves (pure Rust, unit tested)
│   ├── config.rs      settings model, JSON load/save, limits, upgrades (unit tested)
│   ├── presets.rs     the ready-made scroll styles (unit tested)
│   ├── target.rs      which window gets the wheel: exe name, elevation, control class, games
│   ├── tray.rs        tray icon, tray menu, config reloads, hook watchdog
│   ├── settings.rs    the settings window (native Win32 controls)
│   ├── autostart.rs   "Start with Windows" registry value
│   ├── instance.rs    single-instance mutexes and messages between processes
│   ├── icon.rs        the app icon, drawn in code (also used by build.rs)
│   └── win.rs         small Win32 helpers
├── examples/
│   └── wheel_probe.rs diagnostic window that measures wheel events
├── res/
│   └── silkscroll.manifest  common controls v6, per-monitor DPI, asInvoker
├── installer/
│   ├── silkscroll.iss   Inno Setup script: install, upgrade in place, uninstall
│   ├── build.ps1        builds dist\SilkScroll-Setup.exe
│   └── smoke-test.ps1   CI check: install, upgrade over a running copy, uninstall
├── build.rs           renders the .ico and embeds icon, manifest and version info
├── docs/              architecture notes and screenshots
└── .github/           CI, release workflow, issue and PR templates
```

The rule of thumb: **logic that can be tested without Windows lives in `animator.rs`, `easing.rs` and
`config.rs`**, and everything that calls Win32 is kept in the other modules.

## Troubleshooting

**Scrolling isn't smooth in one app.** Scroll in it once, then open the tray menu: the greyed first line says
what SilkScroll did with that scroll and why.
- *Runs as administrator*: Windows doesn't let a normal app send input to an elevated one, so SilkScroll leaves
  those windows alone. Run SilkScroll as administrator too if you need it there.
- *Fullscreen app or game*: untick **Skip fullscreen apps (games)**, or add a profile for the app (a profile
  doesn't help while the app has captured the pointer).
- *Touchpad or high-resolution wheel*: those are left alone while **Ignore touchpad** is ticked. Mice such as
  the Logitech MX series send fractions of a notch; either untick **Ignore touchpad**, or keep the mouse
  software's own smooth scrolling. Don't run both.
- *Scrolls in fixed steps*: text boxes (Notepad, Notepad++, dialogs), lists, drop-down boxes, spin boxes, sliders and menus
  move in whole lines or steps, so smoothing would only delay them; they always get the original notches. WPF
  apps move a fixed 48 px per wheel message, so dozens of small events would make them jump far too far; add
  the app with **+** to force smoothing anyway.
- *Remote desktop or virtual machine*: Remote Desktop, Citrix, VMware Horizon, AnyDesk, TeamViewer, RustDesk,
  Parsec, Moonlight, Steam Remote Play, Hyper-V, VMware, VirtualBox and Xbox Game Bar pass the wheel to another
  computer or an overlay, which does its own scrolling. Add a profile to force smoothing.
- Wheel events sent by AutoHotkey, remappers or remote-control tools are left alone so scripts scroll exactly
  what they send. Set `smooth_injected_input` to `true` in the config file to smooth them too.
- Check that the app isn't listed as *(off)* in the settings window.

**Scrolling feels laggy or floaty in Chrome, Edge, Brave or Firefox.** The browser animates every wheel event
itself as well. Turn its own smoothing off: `chrome://flags/#smooth-scrolling` (or `edge://flags`,
`brave://flags`) → *Disabled*; in Firefox, *Settings → General → Browsing* → untick *Use smooth scrolling*.

**File Explorer or Excel still scroll in steps.** These views move in whole lines or rows; a smoother can only
spread the jumps over time. Disable SilkScroll for them if that feels worse.

**An app scrolls much too fast or jumps.** It probably treats every wheel message as a whole notch. Add it with
**+** and untick **Enable for this app**, or use **Disable for *app.exe*** in the tray menu.

**A game reacts strangely to the wheel.** Leave **Skip fullscreen apps (games)** ticked (it also catches games
that capture the pointer and games installed by Steam or the Xbox app), or disable SilkScroll for the game's exe.

**AutoHotkey wheel hotkeys or X-Mouse Button Control fire many times per notch.** Every low-level hook sees
SilkScroll's small replayed events. Disable SilkScroll for the app where the hotkey matters, or make the hotkey
ignore events smaller than a notch.

**Smoothing stopped working after sleep or hibernation.** Windows silently removes a mouse hook that answers too
slowly; SilkScroll notices and puts it back within about a second of moving the mouse. If it doesn't come back,
choose **Exit** in the tray menu, start SilkScroll again and please report it.

**My settings were reset.** SilkScroll couldn't read `config.json` at startup (for example after a hand edit with
a typo). The old file is kept next to it as `config.bad-<time>.json`, and a notification said so.

**Scrolling feels doubled or wobbly.** Another smoothing tool is running at the same time, such as a mouse
driver's smooth-scrolling option or another scrolling utility. Use only one.

**My antivirus flags SilkScroll.** Global mouse hooks plus `SendInput` are also what some malware uses, so
heuristic scanners sometimes flag tools like this. The full source is here; build it yourself if you prefer.

**Ctrl + wheel doesn't zoom smoothly.** That's intentional: Ctrl, Alt and Win + wheel are passed through
unchanged so zoom and other shortcuts behave exactly as before, and so is the wheel while a mouse button is held
(for tab-switching gestures). Shift + wheel is passed through too, so apps
scroll sideways their own way, unless **Shift + wheel scrolls horizontally** is ticked. Pressing one of these
keys while a glide is still running stops the glide, so it can't turn into an unwanted zoom.

## Uninstall

**Installed:** open *Settings → Apps → Installed apps*, find **SilkScroll** and choose **Uninstall**. The
uninstaller closes SilkScroll, removes it from startup and asks whether to delete your settings too.

**Portable:** right-click the tray icon and untick **Start with Windows**, choose **Exit**, then delete
`silkscroll.exe` and, optionally, your settings folder `%APPDATA%\SilkScroll`.

SilkScroll writes nothing else to your system.

## Contributing

Contributions are welcome: bug reports, app compatibility notes, docs, and code. Start with
[CONTRIBUTING.md](CONTRIBUTING.md), which covers the development setup, coding conventions, how to add a new
setting, and the release process. Please follow the [Code of Conduct](CODE_OF_CONDUCT.md), and report security
issues as described in [SECURITY.md](SECURITY.md).

## License and credits

SilkScroll is released under the [MIT License](LICENSE).

Third-party crates and their licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

SilkScroll is an independent project written from scratch. It is not affiliated with any commercial
smooth-scrolling product.
