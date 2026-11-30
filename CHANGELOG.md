# Changelog

All notable changes to SilkScroll are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[Semantic Versioning](https://semver.org).

## [Unreleased]

## [0.5.0] - 2026-11-30

### Fixed

- **Accidental zoom after scrolling.** Pressing Ctrl (or Alt, Win or Shift) while a glide was still running turned
  the rest of it into Ctrl + wheel, which zoomed browsers and Office. The glide now stops the moment one of these
  keys goes down. Shift + wheel now passes through unchanged, so apps scroll sideways their own way, unless *Shift +
  wheel scrolls horizontally* is ticked (a smoothed copy used to stop short when Shift was let go).
- **Scrolling leaked into other windows.** Moving the pointer to another window before a glide had finished
  scrolled that window instead, skipping its own settings. The glide now stops when the wheel would go to another
  window, or to a list box, spin box or similar control inside the same window, and a mouse click stops it too.
- **Smoothing could stop silently for up to five minutes** after sleep, hibernate or heavy load, when Windows
  removes a slow mouse hook without telling anyone. SilkScroll now notices within about a second (the pointer
  moves but the hook doesn't run) and puts the hook back. It no longer re-installs the hook blindly every five
  minutes; it re-installs it only when it stops responding, and after unlock or resume.
- **Micro-stutter on high-refresh screens.** Frames were timed one after another, so the time spent sending each
  one added up and about one display frame in ten got no update (on a 144 Hz screen). Frames now follow fixed
  deadlines at the refresh rate of the monitor under the pointer (up to 360 Hz), including 59.94 Hz and similar
  rates. The first frame goes out as soon as the notch arrives, one frame sooner than before.
- **Wheel input from other programs** (AutoHotkey, remappers, remote-control tools, UI tests) was smoothed and
  accelerated again, so a script that scrolled 10 notches could scroll more than 30. It is now left alone; set
  `smooth_injected_input` in the config file to smooth it anyway.
- **WPF apps scrolled 20-70 times too far**, because they move a fixed step for every wheel message; a profile you
  add for a WPF app still smooths it. Controls that scroll in whole lines or steps, or animate the wheel themselves
  (text boxes including Notepad and Notepad++, lists, drop-down boxes, rich-edit text, spin boxes, sliders and
  menus, also in WinForms and Delphi apps), scrolled later and choppier or changed their value by several steps per
  notch; they now always get the wheel unchanged. So does the wheel while a mouse button is held (gestures such as
  switching tabs).
- **Acceleration was uneven**: it measured the time between notches when the animator got to them, not when they
  happened, so a steady spin alternated between fast and slow and two notches handled together jumped straight to
  the maximum. It now uses the hook's timestamps, averaged over the last three notches, and counts the time per
  notch, so the small events of a touchpad or high-resolution wheel (with *Ignore touchpad* off) aren't each
  treated as a fast notch.
- **Touchpads and high-resolution wheels**: whole notches inside a touchpad stream were smoothed and accelerated.
  The whole stream is now left alone.
- Step sizes that aren't a whole number of wheel units drifted a little with every notch, and extreme settings
  could send a wheel event too big for apps to read, which then scrolled backwards.
- **Settings were reset without warning** when `config.json` started with a byte-order mark (as some editors and
  Windows PowerShell 5.1 save it) or couldn't be read for a moment at sign-in. UTF-8 with or without a BOM and
  UTF-16 with a BOM are now accepted. A file that is locked at startup is left alone: SilkScroll runs on the defaults
  without saving anything and switches to your settings as soon as the file can be read. A truly broken file is
  kept as `config.bad-<time>.json` (never overwriting an older one) with a notification, and a reset keeps
  *Start with Windows* as it was. Neither the tray nor the settings window saves over a file it can't read; the
  settings window offers to reset a broken file, keeping a copy, and asks before closing with a change it
  couldn't save.
- *Disable for <app>* in the tray, switched back on, left a frozen copy of the default settings behind, so later
  presets and default changes skipped that app.
- The settings window could overwrite a change made from the tray a moment earlier, and a save that failed was
  silently dropped; it is now retried.
- Running a development build could delete or redirect the installed copy's *Start with Windows* entry. *Start
  with Windows* now also undoes a "Disabled" set in Task Manager's Startup apps.
- A tray icon that Explorer failed to add at sign-in is added again, and an elevated SilkScroll now gets
  Explorer's "taskbar created" message, the settings window's reload and the installer's quit request.
- Store apps (Settings, Calculator, Photos, ...) were all treated as `applicationframehost.exe`; each now has its
  own name for per-app settings. With *Scroll inactive windows when I hover over them* turned off in Windows,
  SilkScroll now checks the window that really gets the wheel.
- Fullscreen browsers (F11) are smoothed again; games that capture the pointer or are installed from Steam or the
  Xbox app are skipped even in a window. A profile for an app overrides these guesses, except a captured pointer.

### Changed

- **New motion model.** Each notch starts at full speed and slows down gently (an ease-out curve) instead of
  speeding up first, so a notch moves within one frame and covers half its distance in about 75 ms instead of
  about 145 ms. A notch that arrives while the page is still gliding joins the glide without slowing it, so steady
  scrolling no longer surges at every notch. Distances stay exact.
- The *Pulse* curve is replaced by the ease-out curve; configs that say `pulse` load as `ease_out`. *Tail to head
  ratio* now sets how front-loaded the curve is (range 1.5-10). The *Extra smooth* preset uses a ratio of 3 so its
  longer glide is really longer.
- Remote Desktop, Citrix, VMware Horizon, AnyDesk, TeamViewer, RustDesk, Parsec, Moonlight, Steam Remote Play,
  Hyper-V, VMware, VirtualBox and Xbox Game Bar windows get the wheel unchanged unless you add a profile for them.

### Added

- The tray menu shows what happened to your last scroll, for example "Last scroll in taskmgr.exe: runs as
  administrator; Windows blocks smoothing" or "sent by another program, passed through", so a pass-through no
  longer looks like a bug.
- The settings window shows when SilkScroll is turned off, with a *Turn on* button.
- `examples/wheel_probe.rs` measures timing, frame coverage and the new safety rules (`--raw`, `--leave-after`,
  `--ctrl-after`, `--click-after`).

## [0.4.0] - 2026-10-17

### Added

- **Presets:** a *Preset* drop-down in the settings window with five ready-made scroll styles: Default, Extra
  smooth, Responsive, Precise and Fast scroll. Choosing one fills in the five values; editing a value shows
  *Custom*. Works for the default profile and for each app.
- *Preset (all apps)* submenu in the tray menu for quick switching.
- The Help dialog lists the presets and what each one feels like.

## [0.3.0] - 2026-10-17

### Added

- **Installer** (`SilkScroll-Setup.exe`): per-user install with a choice of folder, Start menu and optional
  desktop shortcut, *Settings > Apps* uninstall entry, and launch on finish. Running a newer setup closes the
  running SilkScroll and upgrades it in place, keeping your settings. Uninstalling also removes the startup entry
  and offers to delete your settings.
- Starting a different copy of SilkScroll (for example a newer download) now closes the older copy that is running
  and takes over, instead of leaving the old version active.
- Version details (product name, version, copyright) in the exe's *Properties → Details*.
- Every change to the app pushed to `main` is released automatically as a new patch version, with the installer,
  the portable exe and `SHA256SUMS.txt` attached.

### Changed

- Default acceleration max is now 3x (defaults: step size 120, animation time 360 ms, acceleration delta 70 ms,
  acceleration max 3x, tail-to-head ratio 3).
- Settings saved by an older version whose defaults were never changed are upgraded to the new defaults
  automatically. Customized values and app profiles are kept.
- `--quit` now also closes the settings window and waits until SilkScroll has exited.

## [0.2.0] - 2026-10-17

### Changed

- New default feel: step size 120, animation time 360 ms, acceleration delta 70 ms, acceleration max 7x and
  tail-to-head ratio 3. Existing settings are kept; click **Reset All** on *Default (All Applications)* to switch
  to the new defaults.
- *Start with Windows* is now on by default (release builds only).

## [0.1.0] - 2026-10-17

### Added

- Smooth scrolling engine: low-level mouse hook, per-frame animator, `SendInput` replay with exact distances.
- Easing curves: Pulse (with tail-to-head ratio), Ease-out and Linear.
- Acceleration for fast wheel spins, with configurable window and maximum.
- Per-app profiles keyed by exe name, with app icons in the settings window.
- Settings window with native Windows controls, per-value reset buttons, tooltips and live apply.
- Tray icon with *Disable for app*, *Disable for All Apps*, *Start with Windows* and more.
- Pass-through for Ctrl/Alt/Win + wheel, touchpads, hung windows, elevated apps and fullscreen games.
- Shift + wheel horizontal scrolling and reverse direction options.
- `--settings` and `--quit` command line switches.
- `wheel_probe` example for measuring the smoothing end to end.
