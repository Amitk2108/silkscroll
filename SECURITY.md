# Security policy

SilkScroll installs a system-wide mouse hook and injects input, so we take security reports seriously.

## Supported versions

Only the latest release receives fixes.

## Reporting a vulnerability

Please **do not open a public issue** for security problems. Instead, use GitHub's private reporting: go to the
repository's **Security** tab and choose **Report a vulnerability**. Include the version, steps to reproduce, and
the impact you expect.

You can expect an acknowledgement within a week. We will keep you updated while we work on a fix and credit you
in the release notes unless you prefer otherwise.

## What SilkScroll does and doesn't do

- It acts on mouse wheel events only; every other mouse event passes straight through (a click also stops a
  glide that is still running). On each wheel event, and while a glide runs, it checks whether Ctrl, Alt, Shift or
  Win is held. It does not record input and never reads keystrokes. Wheel events that other programs inject are
  passed through untouched unless `smooth_injected_input` is set in the config file.
- It never opens a network connection.
- It runs with your normal user rights (`asInvoker`) and writes only to `%APPDATA%\SilkScroll` and, while *Start
  with Windows* is on (the default), one value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
  Turning *Start with Windows* on also removes a "disabled" mark Task Manager may have left for SilkScroll under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run`. The
  installer also installs into `%LOCALAPPDATA%\Programs\SilkScroll` (or the folder you choose) and adds a Start
  menu shortcut and an uninstall entry.
