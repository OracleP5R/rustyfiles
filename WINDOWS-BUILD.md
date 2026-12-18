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

**In-place replacement from 1.3.9:** this unsigned OracleP5R build uses the original
`rustyfiles` Velopack ID and `%LOCALAPPDATA%\rustyfiles` installation, not a second
copy. Keep the original installed. Settings and local data paths are unchanged.
Updates inside the app still come from OracleP5R; installing an official build
(including through a package manager) can replace the customizations.

Test on a snapshot first. Back up `%APPDATA%\rustyfiles` and local data outside
both install folders. Restore Explorer as shell, sign back in and exit both apps.
If retiring `OracleP5R.RustyFilesFlashlight`, identify it by its uninstall registry
key and path, not the display name or publisher. Remove only that legacy package
before running the new Setup, as its uninstaller can reset shared integrations.
Launch `%LOCALAPPDATA%\rustyfiles\current\rustyfiles.exe`, verify the version,
shortcuts and settings, then re-enable integrations and the shell last.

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

Pushes to `main` and manual runs of **Build and publish Windows release** on
`main` build both architectures. After tests and both packages pass, Actions
creates `v<workspace version>` on the tested commit and publishes the latest
GitHub Release with installers, portables and full update feeds. No manual tag
is needed. Bump the workspace version and lockfile for each new release.
Already published versions and superseded builds are skipped, never overwritten.
PR checks do not publish. Upstream sync publishes its own tested merge.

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

RustyFiles leaves the closing window at its original opacity by default so
Windhawk can capture it. Test X, Alt+F4 and Ctrl+W on the last tab (set last
tab to close the window). Without an external animator, optionally set
`RUSTYFILES_NATIVE_CLOSE_FADE=1` and restart RustyFiles for the built-in fade.
Leave this unset with Windhawk to avoid fading before its snapshot.

## Automatic upstream releases

`Sync upstream and release` checks `gelenmedya/rustyfiles:main` daily at
04:23 UTC and on manual dispatch from `main`. It batches all new commits
(including prerelease development code) into one stable fork release. No new
commit means no PR, build or tag. The fork increments its own patch number
(e.g. 1.3.1 → 1.3.2), regardless of the upstream workspace version.

Enable Actions and **Settings → Actions → General → Workflow permissions →
Allow GitHub Actions to create and approve pull requests**. Leave the default
token read-only. No PAT is required. Merge commits must be allowed. The bot
does not approve its PR or bypass branch protection. Required human reviews,
restricted tags, or independently required checks can block unattended runs.
GitHub may disable scheduled runs after 60 days without repository activity.

The sync keeps fork workflows, checks key customizations, opens a PR and runs
Windows tests and both package builds on the candidate SHA with read-only
permissions. Formatting is advisory. After merge it checks the merged tree and
publishes the verified x64/ARM64 artifacts and Velopack feeds to a real latest
release. This trusts upstream source, including its build dependencies; green
checks do not prove desktop behavior or guarantee safe binaries.

On failure inspect Actions → Sync upstream and release. Conflicts stop before
pushing; merge upstream manually and resolve them without replacing the fork
workflows or package identity. Failed builds leave the PR open. Close obsolete
sync PRs if newer upstream changes supersede them. If publication fails *after*
merge, check Releases for a draft or existing tag before retrying: the next
scheduled run skips integrated commits. If neither exists, manually run
**Build and publish Windows release** on `main` to rebuild and publish.

## Start diagnostics (1.3.18, installed build)

Opt in just before starting the dock. In normal PowerShell:

```powershell
New-Item -ItemType File -Force "$env:APPDATA\rustyfiles\start-diagnostic.enabled"
```

Restart the dock or sign out and back in within 15 minutes. A running hook
will not notice the marker until restarted. Each newly started keyboard layer
with a fresh marker reports for five minutes using the existing heartbeat.
After seeing `RFSTART begin`, remove the marker to prevent rearming:

```powershell
Remove-Item -LiteralPath "$env:APPDATA\rustyfiles\start-diagnostic.enabled"
```

Compare a bare Win tap, Win+S and Win+E in normal and elevated consoles.
Use empty prompts, never press Enter, and leave a pause between tests.
Filter `rustyfiles.log` for RFSTART only. Counts per heartbeat: down/up are
physical Windows key edges seen by the layer, stale counts edges during stale
heartbeats, cleared means an asynchronous modifier probe cleared the held
state, taken/passed count recognized chords, masked/refused count mask calls
(including Alt). Elevation is sampled at reporting time, not at hardware input;
None means unavailable. No typed characters, titles, process names, or raw
key data are collected by this diagnostic. No upload is performed.

From 1.3.19 the same five-minute session also subscribes to foreground,
show/hide and cloak/uncloak events on the dock UI thread, independently of
keyboard delivery. Check for three `RFSTART observer=... active=true` lines.
Compare a bare Win tap over ordinary and elevated consoles, Win+S, clicking
the dock logo, and deliberately opening Windows Search if available. Pause
three seconds between actions and note the order. `ms` is event time relative
to observer startup. `surface` is a session-local window number (0 if full);
`visible_now`, `focused_now` and dimensions are sampled at the next heartbeat.
Class and host labels are allowlisted. No titles, paths, IDs or screen contents
are written by the observer. A host label is evidence, not proof of a launcher's
purpose. `gone` means the foreground window disappeared before sampling.

### 1.3.20 experimental native Start handoff

Use normal PowerShell just before signing out and back in:

```powershell
Set-Content -LiteralPath "$env:APPDATA\rustyfiles\start-diagnostic.enabled" -Encoding Ascii -Value 'redirect-1.3.20'
```

An empty marker still runs passive diagnostics. Only this exact version-specific
value opts into the experiment during the five-minute diagnostic session. Clear
the marker after startup; restart the dock without it to end early. In replacement
shell mode, look for foreground Search plus the two core-window uncloaks within
120 ms, verify a prior elevated foreground window, request focus back on it once,
and wait for both native windows to hide before opening dock Start. New input
cancels the attempt. This does not redirect elevated shortcuts like Win+S.
Use an empty console prompt; wait until the intended panel has focus before typing.

### 1.3.21 Start diagnostic tray control (supersedes marker instructions)

With the dock keyboard service running, find the red square in the notification
area or overflow. Left-click once to start a new ten-minute Start trace **and**
the experimental redirect described above. Green means active. Click again to
stop early. Right-click in either state for a timestamped Desktop snapshot;
export before starting another session, which replaces the working file under
`diagnostics/start-1.3.21.log` in the settings folder. No marker or reboot needed.
The trace uses elapsed milliseconds, aggregate hook counts, recovery state,
foreground categories (including Brave and test applications), elevation and
launcher events, not text, titles or raw keys. Compare desktop → admin CMD →
clicked desktop → Notepad → Brave, leaving a few seconds between tests.

### 1.3.22 — passive privilege comparison

The tray toggle now logs only: **no experimental foreground request**. Export
as before. The separate `--start-delivery-test` mode runs before shell startup.
Use ordinary PowerShell, running the second line first, and the third only after
closing the first results window. Approve UAC only for the expected executable.

```powershell
$exe = "$env:LOCALAPPDATA\rustyfiles\current\rustyfiles.exe"
Start-Process $exe -ArgumentList '--start-delivery-test' -Wait
Start-Process $exe -ArgumentList '--start-delivery-test' -Verb RunAs -Wait
```

Each run requires OK and stops counting after 30 seconds independently of the
tray. Use the mouse to focus ordinary Notepad, wait a second, tap Ctrl three
times, then click Administrator CMD, wait and repeat. Avoid other typing. Copy
the two summaries separately (Ctrl+C in the result box). Compare counts only
when both foreground groups have samples. Classification samples at 100 ms,
so fast transitions are approximate. The probe does not identify keys, redirect
shortcuts, write files or elevate the dock. Hook ordering can also affect counts.

### 1.3.23 — temporary administrator shortcut trial

With Start and the switcher enabled in the dock, left-click red to begin the
normal ten-minute trace. Middle-click green, verify the executable in the UAC
prompt, and confirm the separate five-minute trial. Yellow means waiting or
unavailable (hover for status); blue indicates a connected helper, not proof
that Windows accepted a shortcut. The timer includes consent time. Middle-click
blue to return to ordinary logging, or left-click to stop both. Right-click
exports the current/last trace. Nothing is registered at login.

Compare the first Win tap, Win+S, Win+E and held Alt+Tab over an empty elevated
console and Task Manager before and during blue. Pause after changing focus;
the helper samples the foreground before enabling shortcuts. Check Notepad as
a control and repeat after stopping. Look for `RFSTART source=admin-trial`
before the dispatch stage. The app and all UI stay in the ordinary dock; the
helper uses the existing shortcut layer and sends fixed actions, not key data.
It exits on loss of the dock heartbeat. Do not permanently elevate the app.

### 1.3.26 — independent shortcut sessions

With the dock and keyboard integration running, enable **Settings → Dock → General → Keyboard compatibility and diagnostics icon** (off by default). Icon visibility and the optional startup prompt preference are saved, never consent. With the icon enabled, Settings offers Authorize, Stop, Shortcut status (notification), Toggle trace and Export. The startup prompt requests fresh approval once per Dock process; declining does not trigger retries. Middle-click and approve the Windows prompt for elevated shortcut support until stopped, Dock exit or sign-out; middle-click again to stop. No keyboard service, task or separate executable is installed. Left-click toggles a separate ten-minute local diagnostic trace. Right-click exports to Desktop. Red means idle, yellow waiting or unavailable, blue connected, green tracing only, purple both. Hover for status.

Windows acceptance checks: start support with logging off; test Win, Win+S, Win+E and both Alt+Tab directions in administrator PowerShell. Toggle logging twice without interrupting support. Check that support remains active after the ten-minute trace expires, UAC cancellation, disabling the setting, dock exit and uninstall. Confirm no `--shortcut-trial` process remains after shutdown, no automatic elevation on restart, and uninstall removes versioned start logs under the settings diagnostics directory but preserves Desktop exports and unrelated files.

### Extra keys (Windows Dock)

Settings → Actions → Extra keyboard keys: choose a supported key or click Detect and press it within 10 seconds while Settings has focus. Choose an action, then Save. Edit and Remove manage the saved list. Assignments are independent; Windows default removes one. Applications take an absolute `.exe` path without arguments. A sequence is one to eight comma-separated shortcuts, e.g. `Ctrl+A, Ctrl+C`. Test in an ordinary Notepad window. The non-elevated Dock registers only assigned keys; firmware-only Fn keys, keys Windows reserves and vendor-specific events may not register. No registry remapping is performed. Check mappings after restarting the Dock and verify that clearing a mapping restores default behavior. Check the LibreOffice Start Center, Calc and Writer with the Dock pinned and unpinned.
