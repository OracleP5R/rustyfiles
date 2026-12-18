# Keeping shell shortcuts available over elevated windows

Proposal for review, not a feature available in this branch.

When an administrator terminal or Task Manager has focus, compare Start,
Quick Search, Win+E and Alt+Tab with the same actions over a normal terminal.
Record separately whether the shell saw the shortcut, displayed its UI and
actually received keyboard focus. Windows integrity boundaries (including
UIPI message restrictions), hook delivery and foreground activation rules are
separate concerns. A successful activation request is not proof of focus.

## Decision requested

Keep the file manager, Dock, launch actions and settings at normal integrity.
Should we evaluate a signed UIAccess component first, or support a separate
UAC-approved shortcut listener on unsigned builds too? Neither should run on
the secure desktop. Leave compatibility off by default.

### Signed deployment

Signing the current executable alone does not grant UIAccess. If the feature
qualifies as an assistive technology use case, evaluate a minimal executable
with `asInvoker` and `uiAccess="true"`, a trusted signature and a protected
installation path such as Program Files. Verify the resulting token and test
under default Windows policy. Do not assume portable or per-user installs
qualify, weaken policy or give the file manager UIAccess. This may avoid a
recurring elevation prompt; it does not guarantee foreground activation.

See [Microsoft's UI Automation security guidance](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-securityoverview).

### Unsigned prototype and shipping requirements

The [fork prototype](https://github.com/OracleP5R/rustyfiles/blob/b142d1be/crates/rf-win/src/shortcut_trial.rs)
uses a second process of the same executable. That is useful for comparison,
not a recommendation to elevate a user-writable installation. For shipping:

- Describe the component and its privileges before consent. Request UAC on
  enable and again at each subsequent login while enabled. Cancellation leaves
  normal shortcuts available. Persist only the preference, never elevation.
- Require a protected helper and dependency path. Validate the peer and login
  session, reject replayed or malformed messages and fail closed on disconnect.
  A window handle, PID or heartbeat alone is not authentication.
- Report only fixed shortcut actions to the normal shell. No arbitrary keys,
  command lines, paths, plug-ins or privileged launch operations. Avoid duplicate
  delivery while switching listeners. Never forward typed text.
- No session timer. Stop on disable, owner exit, sign-out, shutdown or restart.
  No service or scheduled task. Stop before updates and uninstall; remove the
  component, registration and diagnostics with RustyFiles.

## Focus and diagnostics

For a confirmed choice from an elevated origin, sample the input timestamp and
foreground root before switcher teardown. After 85 ms allow at most one retry
if compatibility is still active, input is unchanged, no new switcher is open,
the same origin is still foreground and the distinct target still exists and
is not cloaked. Revalidate before switching. Never retry cancellation or follow
a user to a different window. The timestamp is a guard, not a lock.

Diagnostics need separate consent and an independent ten-minute limit. Record
only action categories, timing and outcomes, not typed input, titles, paths or
clipboard contents. Stopping diagnostics must not stop compatibility or vice versa.

## Acceptance checks before shipping

1. Compare normal and elevated Command Prompt, PowerShell and Task Manager.
   Exercise forward and reverse switching, minimized targets and Escape.
2. During the retry interval type, click elsewhere, reopen the switcher or
   close the target. Verify no late focus steal or duplicate action.
3. Decline UAC, terminate either process, disconnect the session and reconnect.
   Check fallback, then sign out and reboot separately to verify fresh consent.
4. Inspect diagnostics after ten minutes with compatibility still active.
   Uninstall while active and check for processes, files and registration.
5. Repeat on Windows 10 and 11. Test signed and unsigned builds separately;
   verify unsupported installation paths fail safely.
