# RustyFiles Flashlight – unsigned Windows test packages

**Double-click `Build-Windows.cmd`** in a trusted, extracted checkout on x64
Windows 10 (build 19041+, preferably 22H2) or Windows 11. Use a short local
path such as `C:\src\rustyfiles`. No elevated terminal is needed. Approve missing
build dependencies when prompted, including any vendor license
or UAC dialogs. The launcher opens the output folder, not the installer.
If WinGet is absent, install Microsoft App Installer from the Store page that
opens and rerun. If a reboot is requested, reboot and double-click again.
Windows must allow local PowerShell scripts under your existing policy; if
blocked, ask your administrator for approval. See `target/installer/bootstrap.log`
and `target/installer/build-x64.log`. For existing incomplete VS installations
use Visual Studio Installer > Modify rather than uninstalling anything.

Use a clean x64 Windows VM for testing.
Do not test alongside official RustyFiles: the package and update IDs differ but
settings, running processes and shell registrations are not isolated. Installing
can change file manager and dialog defaults. Snapshot the VM first.

```powershell
powershell.exe -File ./build-installer.ps1 -WhatIf
powershell.exe -File ./build-installer.ps1
powershell.exe -File ./build-installer.ps1 -Arch arm64
```

Review prompts or pass `-Yes` to approve dependencies. `-NoBootstrap` requires
all tools including the local vpk tool to exist. WinGet checks manifest hashes;
do not override verification failures. Use official Rustup (stable MSVC), VS 2022
Desktop development with C++ and Windows SDK, .NET 8 SDK, and for cross builds
LLVM clang and VS ARM64 tools. Reopen PowerShell after installing tools. Use
Visual Studio Installer > Modify if an existing installation lacks components.
Use a trusted checkout; Cargo build scripts and NuGet tools execute code.

Each successful build replaces `target/installer/<arch>/` with Setup.exe and
Portable.zip (product/channel prefixed), full update package and feed. Logs:
`target/installer/build-<arch>.log`. No application installation or signing.

Actions builds both architectures on the working branch push or manual dispatch
(once workflow exists on default branch). Download windows-x64 / windows-arm64.
Tests gate publication; rustfmt reports only. Fork feed: OracleP5R/rustyfiles
(see installer.rs, settings_view.rs and release workflow guard). For publication
only, after approval and review, use a fresh matching workspace version, e.g.
`git tag v1.2.3` then `git push origin refs/tags/v1.2.3`. No delta generation.

## Desktop acceptance checks (Windows, pending)

Enable the dock and RustyFiles desktop, then Settings → Desktop → El feneri.
This is an independent implementation from the Windhawk description by
dantepicachu (no clear license in the attachment; no source copied).
Flashlight and background double-click are opt-in. Idle/active defaults are
0/255, radius 200 logical pixels, delay 500 ms, fade 800 ms. Selected icons
and rename editors remain legible. Hidden mode is visual, not a click lock.

- Move over icons on two different DPI monitors, stop, check the fade and
  that frame requests cease. Repeat with static and live wallpaper.
- Hide labels, select, F2 rename and cancel; enable background double-click,
  toggle twice and check both monitors. Double-click an icon to open normally.
- With shortcut arrows both shown and hidden, repeat for file and application
  shortcuts: single select, marquee, open, move to a grid cell, drag a file
  onto a compatible program shortcut and check it receives the same file.
  Compare shortcut targets and hashes before and after toggling the badge.
- Drag from another window and check nearby icons reveal during movement.

## Windhawk: Windows Animations - Fork 1.3.7 (ReDrag)

Enable the mod in Windhawk for the target applications. Enable **Animate app
launches** (off by default), **Animate minimizing**, **Animate restoring** and
**Animate closing**. For applications that hide instead of exiting, optionally
enable **Animate windows hidden to the tray**. Restart the target apps.

Test a desktop app from a cold launch, minimize and restore by clicking its
dock icon, restore via Alt+Tab, then close from the dock. Compare with caption
buttons. The target handles standard window commands; no effects are bundled.
Protected apps, custom message handlers and asynchronous launches may not
animate. A successful post does not guarantee the application handles it.
If a window stays invisible in Explorer-less shell mode or ignores commands,
set the user environment variable `RUSTYFILES_LEGACY_WINDOW_ACTIONS` to `1`
and sign out and in to restore the previous minimize/restore path. Remove it
and sign in again to re-enable caption commands.
