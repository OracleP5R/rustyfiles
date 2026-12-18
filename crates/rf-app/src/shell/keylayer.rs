//! The shell host's opt-in keyboard layer, the app's side (shell plan increment B7; the rules and the design are in
//! `docs/design/shell-keys.md`, the hook and its callback are `rf_win::winkey`).
//!
//! Two settings, both OFF by default, each one switch on the dock's Settings page:
//! * `shell_win_key`: a tap of the Windows key alone toggles OUR Start panel (`dock::toggle_start`) instead of Windows' Start;
//! * `shell_own_switcher`: Alt+Tab opens OUR switcher (`shell::switcher::open` with `hooked: true`) and the chord's effects drive it
//!   (`apply_effect`); `on_closed` tells the chord when the switcher closes by itself.
//!
//! WHAT RUNS WHEN. Nothing exists while both settings are off: no hook, no thread, no timer, no task. When the first goes on the host
//! makes a [`KeysHost`] (the service with the one keyboard hook, the dispatcher thread that carries the callback's posts, and two
//! tasks: one that receives the posts, one that beats the heartbeat every 250 ms); when both are off, at quit ([`stop`], called by the
//! dock's shutdown) and when the global is dropped, all of it is removed.
//!
//! FAIL OPEN. The beat is what proves this thread is alive: when it stops (this thread stuck for a second) the hook passes every key
//! (`rf_win::winkey::shared`). An exclusive full-screen program in front stands the switcher down too (`dock::is_fullscreen` plus
//! exclusive Direct3D, stamped with the beat), but only while Explorer is there to answer Alt+Tab: as the shell there is no other
//! switcher (`windows_switcher_takes_full_screen`). A borderless full-screen window does not stand it down, because our switcher can
//! open over one, and choosing a window in it takes the game out of focus.
//!
//! WIN+E, WIN+D AND WIN+SHIFT+S (same switch as the Windows key, `shell_win_key`): Explorer answers these chords, and without it they are
//! dead. While the shell host runs with NO Explorer owning the shell window (`live::current()` is `Shell`), Win+E opens a rustyfiles
//! window (This PC / Home), Win+D shows the desktop (our Show Desktop, `rf_win::desktop::showdesktop`) and Win+Shift+S starts our own
//! screen snip (`crate::snip`). Win+. and Win+V ask the Windows input panel for its emoji and clipboard views (issue 1097).
//! Beside Explorer these chords are left to it (`combos_wanted`). The list is in docs/design/shell-keys.md.
//!
//! LOGGING. Lines say what was DECIDED ("start: toggled", "switcher: opened"), never a key code. `RUSTYFILES_KEYS_LOG_ONLY=1` makes
//! the layer decide and log but swallow nothing, send nothing and open nothing: the first thing to try (the log says "would ...").
//!
//! The decision of what to do with a post is [`handle`], over the [`Actions`] trait; the tests drive it with a fake and with the real
//! service over a fake feed. The real [`GpuiActions`] is exercised only in a live run.

use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use gpui_kit::*;
use rf_win::shellhost::ShellMode;
use rf_win::shellhost::input_panel::{self, View};
use rf_win::switcher::chord::{Effect, Scope};
use rf_win::switcher::hook::LowLevelHook;
use rf_win::winkey::{Beat, ClipKey, Combo, Deliver, HEARTBEAT_EVERY_MS, KeyService, Posted, Shared};

use super::switcher::{self, Closing, OpenRequest};
use crate::dock::parts::Part;
use crate::settings::Settings;

/// `RUSTYFILES_KEYS_LOG_ONLY=1`: decide and log, swallow nothing, send nothing, open nothing.
pub const ENV_LOG_ONLY: &str = "RUSTYFILES_KEYS_LOG_ONLY";

/// Whether the value of [`ENV_LOG_ONLY`] switches log-only mode on: exactly "1".
pub fn log_only_from(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

/// Which of the two layers the settings ask for: (Windows key, Alt+Tab).
pub fn wanted(s: &Settings) -> (bool, bool) {
    // (the dock switch and each part's own value: `dock::parts`; the Windows key opens OUR Start only while our Start is on: with it
    // off the key is Windows' own, as the Start button's click is (issue 155: the key still opened ours))
    (crate::dock::parts::runs(s, Part::WinKey) && s.dock_own_start, crate::dock::parts::runs(s, Part::Switcher))
}

/// Whether the replacement-shell chords are ours: the Windows-key switch is on and Explorer is absent
/// (`mode` is what the host last saw; `None` leaves them to Windows).
pub fn combos_wanted(win_key: bool, mode: Option<ShellMode>) -> bool {
    win_key && mode == Some(ShellMode::Shell)
}

fn windows_switcher_takes_full_screen(exclusive_fullscreen: bool, mode: Option<ShellMode>) -> bool {
    exclusive_fullscreen && mode != Some(ShellMode::Shell)
}

/// Whether Win+V (or Win+.) opens OUR clipboard panel instead of Windows' input panel: the view is the clipboard, the Settings switch is
/// on, and the replacement-shell chords are ours (shell mode with the Windows key switch on). Pure.
pub fn clip_panel_takes(view: View, switch_on: bool, win_key: bool, mode: Option<ShellMode>) -> bool {
    view == View::Clipboard && switch_on && combos_wanted(win_key, mode)
}

/// The one line the host writes when the layer is ready (or its state changed): what each key now does. Never names a key code.
pub fn ready_line(win_key: bool, own_switcher: bool, combos: bool, log_only: bool) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if win_key {
        parts.push("a tap of the Windows key opens our Start panel");
        parts.push(if combos {
            "Win+E opens a file window, Win+D shows the desktop, Win+R opens Run, Win+Shift+S starts the screen snip, and Win+. and Win+V ask for the Windows input panel"
        } else {
            "Win+E, Win+D, Win+R, Win+Shift+S, Win+. and Win+V are left to Explorer"
        });
    }
    if own_switcher {
        parts.push("Alt+Tab opens our switcher");
    }
    let tail = if log_only { " (log only: nothing is swallowed, sent or opened)" } else { "" };
    format!("keys: ready - {}{}", parts.join("; "), tail)
}

// ---------------------------------------------------------------- what a post does (pure over a trait)

/// What the host can be asked to do with a post.
pub trait Actions {
    /// Opens the Start panel, or closes it when it is open. False when it could not be opened.
    fn toggle_start(&mut self) -> bool;
    /// The native menu may be opening after a refused mask.
    fn start_handoff(&mut self) {}
    /// Asks Windows to open ITS Start (a tap of the Windows key, sent as an injected event, which the layer ignores). The way out when
    /// our panel could not open after the layer had already kept Windows' Start shut for this tap.
    fn windows_start(&mut self);
    /// Opens the switcher for the opening numbered `seq`. False when it could not be opened.
    fn open_switcher(&mut self, scope: Scope, backwards: bool, seq: u16) -> bool;
    /// Win+E: a rustyfiles file window.
    fn open_files_window(&mut self);
    /// Win+D: our Show Desktop (minimizes the windows, or brings them back).
    fn show_desktop(&mut self);
    /// Win+R: Windows' native Run dialog (issue 1075). False when it could not be opened.
    fn open_run_dialog(&mut self) -> bool;
    /// Fallback when Windows' native Run dialog cannot open without Explorer (issue 1075).
    fn open_quick_search(&mut self);
    /// Win+I: Windows Settings, which only Explorer opens for that key (issue 2279).
    fn open_windows_settings(&mut self);
    /// Win+X: the Start button's menu of system tools, which only Explorer opens for that key. False when there is no Dock to open it.
    fn open_system_menu(&mut self) -> bool;
    /// Win+Tab with no Explorer: our window switcher, open until a window is chosen (Explorer's Task View is not there). False when
    /// it could not be opened.
    fn open_task_view(&mut self) -> bool;
    /// Win+Shift+S: our screen snip.
    fn start_snip(&mut self);
    /// Win+. or Win+V: ask Windows to show the appropriate input panel view.
    fn show_input_panel(&mut self, view: View);
    /// A key of our clipboard panel's list (only posted while the panel is open): moves the selection, pastes, closes or deletes.
    fn clip_key(&mut self, key: ClipKey);
    /// Win+Space: the window in front switches to the next keyboard layout.
    fn next_layout(&mut self);
    /// Win+1 .. Win+9: the dock's n-th app (0-based), as a click on its icon.
    fn dock_app(&mut self, n: u8);
    /// Win+S or Win+Q: the dock's search, as a click on it. False when it could not be opened.
    fn open_search(&mut self) -> bool;
    /// Win+A: the dock's control centre, as a click on its network or volume symbol. False when it could not be opened.
    fn toggle_control_centre(&mut self) -> bool;
    /// Win+N: the dock's notification panel, as a click on the bell. False when it could not be opened.
    fn toggle_notifications(&mut self) -> bool;
    /// An effect of the chord, for the open switcher.
    fn apply(&mut self, effect: Effect);
    /// Closes the switcher if one is open and says whether there was one.
    fn close_switcher(&mut self) -> bool;
    /// A log line (what was decided).
    fn log(&mut self, line: &str);
}

/// Does what a post asks. In log-only mode nothing is done and the line says what would have been.
pub fn handle(p: Posted, log_only: bool, shared: &Shared, a: &mut dyn Actions) {
    match p {
        Posted::StartHandoff => {
            if !log_only && shared.win_on() {
                a.start_handoff();
            }
        }
        Posted::StartTap => {
            if log_only {
                a.log("start: would toggle (log only)");
            } else if a.toggle_start() {
                a.log("start: toggled");
            } else {
                // the mask key already kept Windows' Start shut for this tap: without this the Windows key would do nothing at all
                a.windows_start();
                a.log("start: our panel could not be opened; Windows' Start was asked for");
            }
        }
        Posted::Chord { effect: Effect::Open { scope, backwards }, seq } => {
            if log_only {
                a.log("switcher: would open (log only)");
            } else if a.open_switcher(scope, backwards, seq) {
                a.log("switcher: opened");
            } else {
                // the swallowed chord is given up at once: Alt+Tab goes to Windows until Alt is released
                shared.give_up(seq);
                a.log("switcher: could not be opened; the chord was given up");
            }
        }
        Posted::Chord { effect, .. } => {
            // (what is said about the two effects that end a chord: the verb for log-only, the verb for done)
            let what = match effect {
                Effect::Choose => Some(("choose", "chose")),
                Effect::Cancel => Some(("cancel", "cancelled")),
                _ => None,
            };
            if log_only {
                if let Some((would, _)) = what {
                    a.log(&format!("switcher: would {would} (log only)"));
                }
                return;
            }
            a.apply(effect);
            if let Some((_, done)) = what {
                a.log(&format!("switcher: {done}"));
            }
        }
        Posted::WinCombo(Combo::Explorer) => {
            if log_only {
                a.log("win+e: would open a file window (log only)");
            } else {
                a.open_files_window();
                a.log("win+e: opened a file window");
            }
        }
        Posted::WinCombo(Combo::Desktop) => {
            if log_only {
                a.log("win+d: would show the desktop (log only)");
            } else {
                a.show_desktop();
                a.log("win+d: show desktop toggled");
            }
        }
        Posted::WinCombo(Combo::Run) => {
            if log_only {
                a.log("win+r: would open the Run dialog (log only)");
            } else if a.open_run_dialog() {
                a.log("win+r: opened the Run dialog");
            } else {
                a.open_quick_search();
                a.log("win+r: Windows' Run dialog could not be opened; quick search was opened");
            }
        }
        Posted::WinCombo(Combo::Settings) => {
            if log_only {
                a.log("win+i: would open Windows Settings (log only)");
            } else {
                a.open_windows_settings();
                a.log("win+i: opened Windows Settings");
            }
        }
        Posted::WinCombo(Combo::App(n)) => {
            if log_only {
                a.log(&format!("win+{}: would open the dock's app (log only)", n + 1));
            } else {
                a.dock_app(n);
                a.log(&format!("win+{}: the dock's app", n + 1));
            }
        }
        Posted::WinCombo(Combo::SystemMenu) => {
            if log_only {
                a.log("win+x: would open the system tools menu (log only)");
            } else if a.open_system_menu() {
                a.log("win+x: the system tools menu");
            } else {
                a.log("win+x: no Dock to open the system tools menu on");
            }
        }
        Posted::WinCombo(Combo::TaskView) => {
            if log_only {
                a.log("win+tab: would open the window switcher (log only)");
            } else if a.open_task_view() {
                a.log("win+tab: the window switcher");
            } else {
                a.log("win+tab: the window switcher could not be opened");
            }
        }
        Posted::WinCombo(Combo::Search) => {
            if log_only {
                a.log("win+s: would open the dock's search (log only)");
            } else if a.open_search() {
                a.log("win+s: the dock's search");
            } else {
                a.open_quick_search();
                a.log("win+s: dock unavailable, requested quick search");
            }
        }
        Posted::WinCombo(Combo::ControlCentre) => {
            if log_only {
                a.log("win+a: would open the dock's control centre (log only)");
            } else if a.toggle_control_centre() {
                a.log("win+a: the dock's control centre");
            } else {
                a.log("win+a: the dock's control centre could not be opened");
            }
        }
        Posted::WinCombo(Combo::Notifications) => {
            if log_only {
                a.log("win+n: would open the dock's notifications (log only)");
            } else if a.toggle_notifications() {
                a.log("win+n: the dock's notifications");
            } else {
                a.log("win+n: the dock's notifications could not be opened");
            }
        }
        Posted::WinCombo(Combo::Snip) => {
            if log_only {
                a.log("win+shift+s: would start the screen snip (log only)");
            } else {
                a.start_snip();
                a.log("win+shift+s: screen snip started");
            }
        }
        Posted::WinCombo(Combo::InputPanel(view)) => {
            if log_only {
                a.log(&format!("{}: would ask for the Windows input panel (log only)", view.shortcut()));
            } else {
                a.show_input_panel(view);
            }
        }
        Posted::WinCombo(Combo::NextLayout) => {
            if log_only {
                a.log("win+space: would switch to the next keyboard layout (log only)");
            } else {
                a.next_layout();
            }
        }
        Posted::ClipKey(key) => {
            if log_only {
                a.log("clipboard panel: would take a key (log only)");
            } else {
                a.clip_key(key);
            }
        }
        Posted::Lost => {
            if !log_only && a.close_switcher() {
                a.log("switcher: closed (the keyboard layer lost track of the chord)");
            }
        }
    }
}

// ---------------------------------------------------------------- the real actions

use rf_win::window::native_start_host;

fn search_wanted(dock_owns_win: bool, replacement_shell: bool, opted_in: bool) -> bool {
    dock_owns_win && (replacement_shell || opted_in)
}

struct GpuiActions<'a> {
    trial: bool,
    cx: &'a mut App,
    shared: Arc<Shared>,
}

impl GpuiActions<'_> {
    // The elevated window can reclaim focus just after the panel is shown.
    // Retry once, after the shortcut has settled, only against the original
    // foreground. Never reopen a closed panel or override subsequent input.
    fn trial_focus(&mut self, origin: isize) {
        let Some(stamp) = rf_win::window::last_input_stamp() else { return };
        let task = self.cx.spawn(async move |cx| {
            let mut requested = false;
            for delay in [100, 160, 240] {
                cx.background_executor().timer(Duration::from_millis(delay)).await;
                if rf_win::shortcut_trial::state() != rf_win::shortcut_trial::State::Active
                    || rf_win::window::last_input_stamp() != Some(stamp) { return; }
                let Some(panel) = cx.update(|cx| crate::dock::open_start_hwnd(cx)) else { continue };
                let front = rf_win::window::foreground();
                trace_focus("trial-focus", panel);
                if front == panel { continue; }
                if requested || front == 0 || front != origin || rf_win::single_instance::foreground_elevated() != Some(true) { return; }
                requested = rf_win::window::switch_to_start_panel(panel, origin);
                trace_focus("trial-switch", panel);
            }
        });
        self.cx.global_mut::<KeysHost>().handoff = Some(task);
    }

    fn watch_start(&mut self) {
        let diagnostic = self.cx.global::<KeysHost>().diagnostic.is_some();
        let Some(stamp) = rf_win::window::last_input_stamp() else { return };
        let shared = self.shared.clone();
        let task = self.cx.spawn(async move |cx| {
            let unchanged = || shared.win_on() && rf_win::window::last_input_stamp() == Some(stamp);
            let mut last = 0;
            for delay in [80, 120, 200, 300] {
                cx.background_executor().timer(std::time::Duration::from_millis(delay)).await;
                if !unchanged() {
                    return;
                }
                let front = rf_win::window::foreground();
                if front == 0 || front == last {
                    continue;
                }
                last = front;
                if !native_start_host(rf_win::dock::launch::program_of_window(front).as_deref()) {
                    continue;
                }
                // Posted Escape was ignored by SearchHost. Instead make sure
                // our panel exists, then switch to it outside the GPUI borrow.
                if !unchanged() || rf_win::window::foreground() != front {
                    return;
                }
                let ready = cx.update(|cx| crate::dock::start_pending_or_open(cx) || crate::dock::toggle_start(cx));
                if !ready {
                    log::warn!("start handoff: dock unavailable");
                    return;
                }
                for wait in [25, 50, 100, 150] {
                    cx.background_executor().timer(std::time::Duration::from_millis(wait)).await;
                    if !unchanged() || rf_win::window::foreground() != front {
                        return;
                    }
                    let Some(hwnd) = cx.update(|cx| crate::dock::open_start_hwnd(cx)) else { continue };
                    if rf_win::window::switch_to_start_panel(hwnd, front) {
                        if diagnostic { trace_focus("switch-immediate", hwnd); }
                        cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
                        if diagnostic { trace_focus("switch-100ms", hwnd); }
                        log::warn!("start handoff: dock foreground={}", rf_win::window::foreground() == hwnd);
                        return;
                    }
                }
                log::warn!("start handoff: no visible Start panel");
                return;
            }
        });
        self.cx.global_mut::<KeysHost>().handoff = Some(task);
    }
}

impl Actions for GpuiActions<'_> {
    fn start_handoff(&mut self) {
        self.watch_start();
    }

    fn toggle_start(&mut self) -> bool {
        let opening = !crate::dock::start_pending_or_open(self.cx);
        let origin = rf_win::window::foreground();
        let done = crate::dock::toggle_start(self.cx);
        // An accepted mask does not guarantee that Windows stayed closed.
        // Never retry a close or the deliberate Windows fallback.
        if opening && done {
            if self.trial { self.trial_focus(origin); } else { self.watch_start(); }
        }
        done
    }

    fn windows_start(&mut self) {
        // (the dock's own helper for the logo when our Start is switched off; injected, so the layer does not answer it)
        rf_win::dock::triggers::start_menu();
    }

    fn open_switcher(&mut self, scope: Scope, backwards: bool, seq: u16) -> bool {
        let shared = self.shared.clone();
        let trial = self.trial;
        let req = OpenRequest {
            scope,
            backwards,
            hooked: true,
            // (however the switcher closes, the chord of this opening is over: without this it would go on swallowing Tab, the arrows,
            // Enter and Escape for a switcher that is gone)
            on_closed: Some(Rc::new(move |_how: Closing, _cx: &mut App| {
                if trial { rf_win::shortcut_trial::switcher_closed(seq); } else { shared.chord_closed(seq); }
            })),
        };
        let opened = switcher::open(req, self.cx);
        if trial && !opened { rf_win::shortcut_trial::switcher_closed(seq); }
        opened
    }

    fn open_files_window(&mut self) {
        // Use the same settings-aware tab/window and session routing as the dock.
        if ROLE.get() == Some(&Role::Main) {
            crate::workspace::route_ipc_shown(crate::workspace::WIN_E_ARG.to_string(), self.cx);
            return;
        }
        crate::dock::actions::run_rustyfiles(vec![crate::workspace::WIN_E_ARG.to_string()]);
    }

    fn show_desktop(&mut self) {
        toggle_show_desktop();
    }

    fn open_run_dialog(&mut self) -> bool {
        rf_win::shell::open_run_dialog()
    }

    fn open_quick_search(&mut self) {
        crate::dock::actions::run_rustyfiles(vec![crate::quick_search::LAUNCH_ARG.to_string()]);
    }

    fn open_system_menu(&mut self) -> bool {
        crate::dock::open_system_menu(self.cx)
    }

    fn open_task_view(&mut self) -> bool {
        crate::shell::switcher::open_preview(self.cx)
    }

    fn open_windows_settings(&mut self) {
        // (as the Start menu's Settings: lets Settings come to the front, opens on a thread of its own)
        crate::dock::panel_parts::open_uri("ms-settings:");
    }

    fn start_snip(&mut self) {
        crate::snip::start(self.cx);
    }

    fn show_input_panel(&mut self, view: View) {
        let (on, win_key) = self.cx.try_global::<Settings>().map_or((false, false), |s| (s.shell_clip_panel, s.shell_win_key));
        // (our own clipboard panel when it is switched on; when it cannot open, Windows' panel as before)
        if clip_panel_takes(view, on, win_key, super::live::current()) && crate::clip_panel::toggle(self.cx) {
            return;
        }
        self.cx.background_executor().spawn(async move {
            if let Err(e) = input_panel::show(view) {
                log::warn!("{}: the Windows input panel request failed: {e}", view.shortcut());
            }
        }).detach();
    }
    fn clip_key(&mut self, key: ClipKey) {
        crate::clip_panel::key(key, self.cx);
    }
    fn next_layout(&mut self) {
        // (a message to another program's window: off the UI thread, like the input panel)
        self.cx.background_executor().spawn(async move {
            if !input_panel::next_keyboard_layout() {
                log::info!("win+space: no window in front to switch the keyboard layout of");
            }
        }).detach();
    }

    fn dock_app(&mut self, n: u8) {
        crate::dock::open_app_number(usize::from(n), self.cx);
    }

    fn open_search(&mut self) -> bool {
        let origin = rf_win::window::foreground();
        let done = crate::dock::open_search(self.cx);
        if self.trial && done && crate::dock::start_pending_or_open(self.cx) { self.trial_focus(origin); }
        done
    }

    fn toggle_control_centre(&mut self) -> bool {
        crate::dock::toggle_control_centre(self.cx)
    }

    fn toggle_notifications(&mut self) -> bool {
        crate::dock::toggle_notifications(self.cx)
    }

    fn apply(&mut self, effect: Effect) {
        switcher::apply_effect(effect, self.cx);
    }

    fn close_switcher(&mut self) -> bool {
        if !switcher::is_open(self.cx) {
            return false;
        }
        switcher::close(Closing::Cancelled, self.cx);
        true
    }

    fn log(&mut self, line: &str) {
        if self.cx.global::<KeysHost>().diagnostic.is_some() && (line.starts_with("start:") || line.starts_with("win+s:")) {
            rf_win::start_trace::record(format_args!("RFSTART {line}"));
        }
        log::info!("{line}");
    }
}

// ---------------------------------------------------------------- the host

/// Our Show Desktop. The driver remembers which windows it minimized, so it lives as long as the process; the work is done on a thread
/// of its own (it enumerates every window and asks each to minimize or restore, without waiting).
pub(crate) fn toggle_show_desktop() {
    use rf_win::desktop::showdesktop::{Driver, SystemOps};
    static DRIVER: parking_lot::Mutex<Option<Driver<SystemOps>>> = parking_lot::Mutex::new(None);
    let spawned = std::thread::Builder::new().name("rf-show-desktop".into()).spawn(|| {
        // Over Explorer's own desktop (no cover of ours): Explorer's Show Desktop. Ours minimizes the windows that have a minimize box
        // and then raises OUR desktop above the rest; without our desktop there was nothing to raise, so a program with no minimize
        // box (a game launcher drawing its own frame) stayed in front (issue 1811). Explorer's puts its desktop above those too.
        let driver_busy = DRIVER.lock().as_ref().is_some_and(|d| d.showing());
        if !driver_busy && !rf_win::desktop::cover::has_covers() && rf_win::desktop::showdesktop::explorer_running() {
            match rf_win::desktop::showdesktop::explorer_toggle_desktop() {
                Ok(()) => return,
                Err(e) => log::info!("show desktop: Explorer's did not answer ({e}), ours instead"),
            }
        }
        DRIVER.lock().get_or_insert_with(|| Driver::new(SystemOps)).toggle_show_desktop();
    });
    if let Err(e) = spawned {
        log::warn!("win+d: the thread did not start: {e}");
    }
}

struct StartDiagnostic {
    launcher: rf_win::start_trace::LauncherTrace,
    since: std::time::Instant,
    beats: u32,
}

fn diagnostic_path() -> Option<std::path::PathBuf> {
    Some(crate::settings::app_dir()?.join("diagnostics").join(format!("start-{}.log", env!("CARGO_PKG_VERSION"))))
}

fn export_trace() -> std::io::Result<()> {
    use std::io::Write;
    let src = diagnostic_path().ok_or_else(|| std::io::Error::other("missing settings folder"))?;
    let desktop = dirs::desktop_dir().ok_or_else(|| std::io::Error::other("missing Desktop"))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis();
    let data = std::fs::read(src)?;
    let dst = desktop.join(format!("RustyFiles-Start-{}-{stamp}.txt", env!("CARGO_PKG_VERSION")));
    std::fs::File::create_new(dst)?.write_all(&data)
}

impl StartDiagnostic {
    fn begin() -> Option<Self> {
        rf_win::start_trace::begin(&diagnostic_path()?).ok()?;
        rf_win::start_trace::record(format_args!("RFSTART begin version={} role=Dock duration=600s redirect=false dock_rid={:?}", env!("CARGO_PKG_VERSION"), rf_win::single_instance::integrity_rid(None)));
        let launcher = rf_win::start_trace::LauncherTrace::install();
        Some(Self { launcher, since: std::time::Instant::now(), beats: 0 })
    }
}

impl Drop for StartDiagnostic {
    fn drop(&mut self) {
        rf_win::start_trace::record(format_args!("RFSTART end"));
        rf_win::start_trace::finish();
    }
}

pub(crate) fn shortcut_action(action: &str, cx: &mut App) {
    use rf_win::shortcut_trial::{self, State};
    if !cx.has_global::<KeysHost>() || !cx.global::<KeysHost>().controls_visible {
        rf_win::tray::notify("RustyFiles", "Enable the Dock keyboard integration and controls first.");
        return;
    }
    let host = cx.global_mut::<KeysHost>();
    match action {
        "stop" => shortcut_trial::stop(),
        "authorize" if !matches!(shortcut_trial::state(), State::Active | State::Waiting) => {
            handle_control(host, Some(rf_win::tray::TraceAction::Trial), false);
        }
        "trace" => handle_control(host, Some(rf_win::tray::TraceAction::Toggle), false),
        "export" => handle_control(host, Some(rf_win::tray::TraceAction::Export), false),
        _ => {
            let state = shortcut_trial::state();
            let seconds = shortcut_trial::remaining_seconds();
            let trace = host.diagnostic.as_ref().map_or(0, |d| 600u64.saturating_sub(d.since.elapsed().as_secs()));
            rf_win::tray::notify("RustyFiles", &format!("Shortcuts: {state:?} ({seconds}s) · Trace: {trace}s"));
        }
    }
}

fn controls(host: &mut KeysHost, visible: bool, prompt: bool) {
    use rf_win::tray::TraceAction;
    use rf_win::shortcut_trial::{self, State};
    if visible != host.controls_visible {
        host.controls_visible = visible;
        if !visible {
            shortcut_trial::stop();
            host.trial = State::Off;
            if let Some(shared) = host.service.shared() { shared.start_trace.enable(false); }
            host.diagnostic = None;
        }
        rf_win::tray::diagnostic_icon(visible.then_some(false));
    }
    static FIRST_BEAT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
    let startup = FIRST_BEAT.swap(false, std::sync::atomic::Ordering::Relaxed);
    if !visible { return; }
    if startup && prompt && !host.log_only {
        handle_control(host, Some(TraceAction::Trial), false);
    }
    let expired = host.diagnostic.as_ref().is_some_and(|d| d.since.elapsed() >= Duration::from_secs(600));
    let action = if expired { Some(TraceAction::Toggle) } else { rf_win::tray::diagnostic_action() };
    handle_control(host, action, expired);
}

fn handle_control(host: &mut KeysHost, action: Option<rf_win::tray::TraceAction>, expired: bool) {
    use rf_win::tray::TraceAction;
    use rf_win::shortcut_trial::{self, State};
    match action {
        Some(TraceAction::Trial) => {
            if host.log_only || !host.service.installed() {
                rf_win::tray::notify("RustyFiles", "Keyboard integration unavailable. Check the keyboard service and log-only mode.");
            } else if matches!(shortcut_trial::state(), State::Active | State::Waiting) {
                shortcut_trial::stop();
            } else if let Some(shared) = host.service.shared() {
                shortcut_trial::start(shared, host.deliver.clone());
            }
        }
        Some(TraceAction::Export) => {
            let result = if export_trace().is_ok() { "Report saved to Desktop" } else { "Cannot export. Start a trace first and check Desktop access." };
            rf_win::tray::notify("RustyFiles Start", result);
        }
        Some(TraceAction::Toggle) => {
            if host.diagnostic.is_some() {
                if let Some(shared) = host.service.shared() { shared.start_trace.enable(false); }
                rf_win::start_trace::record(format_args!("RFSTART stop expired={expired}"));
                host.diagnostic = None;
            } else {
                host.diagnostic = StartDiagnostic::begin();
                rf_win::start_trace::record(format_args!("RFSTART trial={:?}", shortcut_trial::state()));
                if host.diagnostic.is_none() {
                    rf_win::tray::notify("RustyFiles Start", "Unable to create the diagnostic log");
                } else if let Some(shared) = host.service.shared() {
                    let _ = shared.start_trace.drain();
                    shared.start_trace.enable(true);
                }
            }
            rf_win::tray::diagnostic_icon(Some(host.diagnostic.is_some()));
        }
        None => {}
    }
    let trial = shortcut_trial::state();
    if trial != host.trial {
        if trial == State::Failed { rf_win::tray::notify("RustyFiles", "Shortcut helper unavailable or cancelled. Middle-click to retry."); }
        host.trial = trial;
        rf_win::start_trace::record(format_args!("RFSTART trial={trial:?}"));
        rf_win::tray::diagnostic_icon(Some(host.diagnostic.is_some()));
    }
}

fn trace_focus(stage: &str, target: isize) {
    let front = rf_win::window::foreground();
    let kind = if front == 0 { "none" } else if front == target { "dock" }
        else if native_start_host(rf_win::dock::launch::program_of_window(front).as_deref()) { "native" } else { "other" };
    let elevated = rf_win::single_instance::foreground_elevated();
    rf_win::start_trace::record(format_args!("RFSTART stage={stage} front={kind} elevated={elevated:?}"));
}

struct KeysHost {
    deliver: Deliver,
    controls_visible: bool,
    trial: rf_win::shortcut_trial::State,
    diagnostic: Option<StartDiagnostic>,
    service: KeyService<LowLevelHook>,
    log_only: bool,
    /// The last "ready" line written, so that the same state is not written again at every reload of the settings.
    last_ready: String,
    // (kept alive: dropping a task stops it)
    _beat: Task<()>,
    _posts: Task<()>,
    handoff: Option<Task<()>>,
}

impl Global for KeysHost {}

pub(crate) fn trace_logo(cx: &App) {
    if cx.try_global::<KeysHost>().is_some_and(|h| h.diagnostic.is_some()) {
        rf_win::start_trace::record(format_args!("RFSTART stage=dock-logo"));
    }
}

/// Which process runs the layer: the dock (the shell host: the Windows key, Alt+Tab, and Win+E for the default file manager), or the
/// file manager's own process, which only takes Win+E, and only while no dock runs (one of them takes it, never both).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Dock,
    Main,
}

static ROLE: std::sync::OnceLock<Role> = std::sync::OnceLock::new();

/// Whether this process takes Win+E alone: rustyfiles is the default file manager, and (in the file manager's process) no dock runs.
///
/// WHY (issue 44): Windows 11 26H2 and 25H2 are given a new Win+E path that starts File Explorer directly,
/// without the registry key the default-file-manager setting writes (Directory Opus has the same trouble; their forum names a feature
/// flag, 63202390). Catching the chord with the keyboard layer is what still works, as long as a rustyfiles process runs.
pub fn win_e_wanted(role: Role, default_fm: bool, dock_enabled: bool) -> bool {
    default_fm && (role == Role::Dock || !dock_enabled)
}

/// The file manager's process: whether the dock it leaves Win+E to answers on its pipe (read by [`watch`] every few seconds, off the
/// UI thread). True until the first look, so a dock still starting is not raced for the key. Why (Discord, 2026-12-01): with the
/// Dock switched on in Settings but its process gone (its windows closed), the file manager left Win+E to it and no one took the
/// key, so Win+E opened File Explorer and the log had no "keys:" line at all.
static DOCK_ANSWERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The dock setting as the file manager's process acts on it: on only while a dock answers too.
fn dock_in_charge(role: Role, dock_enabled: bool, dock_answers: bool) -> bool {
    dock_enabled && (role == Role::Dock || dock_answers)
}

/// The settings file was (re)read, or the host started: brings the layer in line with the two settings. Cheap when nothing changed.
pub fn on_settings(cx: &mut App) {
    apply(cx, Role::Dock);
    // (the clipboard history listens only while its panel can open: shell mode, the Windows key switch and its own switch on)
    crate::clip_panel::sync(cx);
}

/// Whether this process's keyboard layer runs and is the shell's own (the dock's process): only then can Win+V reach our clipboard
/// panel. The file manager's process may run a layer too, for Win+E alone.
pub fn takes_shell_chords(cx: &App) -> bool {
    cx.has_global::<KeysHost>() && ROLE.get() == Some(&Role::Dock)
}

/// The clipboard panel is open (`true`): the layer takes the list's keys (arrows, Enter, Esc, Delete) until it is closed. Does nothing
/// while there is no layer.
pub fn set_clip_open(cx: &mut App, on: bool) {
    if cx.has_global::<KeysHost>() {
        cx.global_mut::<KeysHost>().service.set_clip_open(on);
    }
}

/// The file manager's process: takes Win+E while rustyfiles is the default file manager and no dock runs, and looks again every few
/// seconds (the Settings switch writes the registry, not the settings file). Not for test copies.
pub fn watch_main(cx: &mut App) {
    apply(cx, Role::Main);
    watch(cx, Role::Main);
}

/// Looks every few seconds at what the layer depends on outside the settings file (the default-file-manager registration, which the
/// Settings switch writes from another process) and brings the layer in line when it changed.
pub fn watch(cx: &mut App, role: Role) {
    cx.spawn(async move |cx| {
        let mut last = None;
        loop {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let now = cx.update(|cx| (rf_win::default_fm::is_enabled(rf_win::default_fm::CLASSES), cx.try_global::<Settings>().is_some_and(|s| s.dock_enabled)));
            // (the file manager's process also asks whether the dock it would leave Win+E to is there at all)
            let answers = if role == Role::Main && now.1 { cx.background_executor().spawn(async { crate::dock::control::is_running() }).await } else { true };
            let was = DOCK_ANSWERS.swap(answers, std::sync::atomic::Ordering::Relaxed);
            if role == Role::Main && now.0 && now.1 && was != answers {
                log::info!("keys: the dock {}", if answers { "answers again: Win+E is left to it" } else { "does not answer: the file manager takes Win+E" });
            }
            let now = (now.0, now.1, answers);
            if last.is_some_and(|l| l != now) || was != answers {
                cx.update(|cx| apply(cx, role));
            }
            last = Some(now);
        }
    })
    .detach();
}

fn apply(cx: &mut App, role: Role) {
    let _ = ROLE.set(role);
    let (win, alt) = match role {
        Role::Dock => cx.try_global::<Settings>().map_or((false, false), wanted),
        Role::Main => (false, false),
    };
    let dock_enabled = dock_in_charge(role, cx.try_global::<Settings>().is_some_and(|s| s.dock_enabled), DOCK_ANSWERS.load(std::sync::atomic::Ordering::Relaxed));
    let win_e = win_e_wanted(role, rf_win::default_fm::is_enabled(rf_win::default_fm::CLASSES), dock_enabled);
    if !win && !alt && !win_e {
        stop_because(cx, "both settings are off");
        if role == Role::Dock {
            note_hook(win, alt, true);
        }
        return;
    }
    if !cx.has_global::<KeysHost>() {
        start(cx);
    }
    let combos = role == Role::Dock && combos_wanted(win, super::live::current());
    let win_search = cx.try_global::<Settings>().is_some_and(|s| s.dock_win_search);
    let host = cx.global_mut::<KeysHost>();
    host.service.set_combos(combos);
    host.service.set_win_e(win_e);
    // (the dock stands in for Windows' taskbar, whose Win+1 .. Win+9 then do nothing: issue 91, beside Explorer too)
    host.service.set_digits(role == Role::Dock && win && dock_enabled);
    // In shell mode Explorer is absent; beside Explorer respect the opt-in.
    host.service.set_search(search_wanted(role == Role::Dock && win && dock_enabled, combos, win_search));
    // (Win+A and Win+N, beside Explorer too: its Quick Settings and notification panel are not the dock's. Each only while the dock's
    // own panel is on, as the dock's own buttons open it only then)
    let (own_cc, own_notes) = cx.try_global::<Settings>().map_or((false, false), |s| (s.dock_own_control_centre, s.dock_own_notifications));
    let host = cx.global_mut::<KeysHost>();
    host.service.set_panels(role == Role::Dock && win && dock_enabled && own_cc, role == Role::Dock && win && dock_enabled && own_notes);
    match host.service.set_wanted(win, alt) {
        Ok(()) => {
            // the one line that says the layer is ready and what it does now (again when that changes, e.g. Explorer came back)
            let mut line = ready_line(win, alt, combos, host.log_only);
            if win_e && !combos {
                // (with Win+E taken for the default file manager, only the other three chords are left to Explorer)
                line = line.replace("Win+E, Win+D, Win+R and Win+Shift+S are left to Explorer", "Win+D, Win+R and Win+Shift+S are left to Explorer");
                line = if win || alt { format!("{line}; Win+E opens rustyfiles (the default file manager)") } else { "keys: ready - Win+E opens rustyfiles (the default file manager)".to_string() };
            }
            if line != host.last_ready {
                log::info!("{line}");
                host.last_ready = line;
            }
            if role == Role::Dock {
                note_hook(win, alt, true);
            }
        }
        Err(e) => {
            log::warn!("keys: the keyboard layer could not start: {e:#}");
            if role == Role::Dock {
                note_hook(win, alt, false);
            }
        }
    }
}

/// Tells the Dock page whether the hook of the parts that want it could be had (one hook serves both).
fn note_hook(win: bool, alt: bool, ok: bool) {
    use crate::dock::parts::Why;
    for (part, wanted) in [(Part::WinKey, win), (Part::Switcher, alt)] {
        crate::dock::parts_status::note(part, (wanted && !ok).then_some(Why::HookRefused));
    }
}

/// The shell window came or went (`live::on_shell_changed`): Win+E and Win+D follow who owns it.
pub fn shell_changed(cx: &mut App) {
    if cx.has_global::<KeysHost>() {
        on_settings(cx);
    }
}

/// Removes the hook and everything that served it, because the host ends. Safe to call at any time.
pub fn stop(cx: &mut App) {
    stop_because(cx, "the host is ending");
}

/// [`stop`] with the reason that goes into the log line (`keys: layer off, hook removed (<why>)`).
fn stop_because(cx: &mut App, why: &str) {
    if !cx.has_global::<KeysHost>() {
        return;
    }
    let mut host = cx.remove_global::<KeysHost>();
    if ROLE.get() == Some(&Role::Dock) { rf_win::shortcut_trial::stop(); rf_win::tray::diagnostic_icon(None); }
    host.service.stop_because(why);
    // (the panel's keys went with the layer: the panel goes too, and the history stops listening, since nothing can open it now)
    crate::clip_panel::close(cx);
    crate::clip_panel::sync(cx);
}

fn start(cx: &mut App) {
    let log_only = log_only_from(std::env::var(ENV_LOG_ONLY).ok().as_deref());
    if log_only {
        log::info!("keys: log-only mode ({ENV_LOG_ONLY}): decisions are logged, no key is swallowed or sent, nothing is opened");
    }
    let (tx, mut rx) = futures::channel::mpsc::unbounded::<(Posted, bool)>();
    let trial_tx = tx.clone();
    let deliver: Deliver = Arc::new(move |p| { let _ = trial_tx.unbounded_send((p, true)); });
    let service = KeyService::system(Arc::new(move |p| { let _ = tx.unbounded_send((p, false)); }), log_only);
    let posts = cx.spawn(async move |cx| {
        while let Some((p, trial)) = rx.next().await {
            cx.update(|cx| on_posted(p, trial, cx));
        }
    });
    let beat = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_millis(HEARTBEAT_EVERY_MS)).await;
            if !cx.update(beat_once) {
                break;
            }
        }
    });
    cx.set_global(KeysHost { controls_visible: false, deliver, trial: rf_win::shortcut_trial::State::Off, diagnostic: None, service, log_only, last_ready: String::new(), _beat: beat, _posts: posts, handoff: None });
    crate::clip_panel::sync(cx);
}

/// One beat: proves this thread is alive to the hook and lets the service look at the hook. False when the layer is gone.
fn beat_once(cx: &mut App) -> bool {
    if !cx.has_global::<KeysHost>() {
        return false;
    }
    // Only exclusive full-screen stands the switcher down: nothing can be drawn over such a program, while over a borderless
    // full-screen window our switcher can open (and choosing a window there takes the game out of focus).
    let fullscreen = windows_switcher_takes_full_screen(
        crate::dock::is_fullscreen(cx) && rf_win::dock::fullscreen::exclusive_d3d(),
        super::live::current(),
    );
    let prompt = cx.try_global::<Settings>().is_some_and(|s| s.dock_shortcut_prompt);
    let visible = cx.try_global::<Settings>().is_some_and(|s| s.dock_shortcut_controls);
    let dock_start = cx.global::<KeysHost>().diagnostic.as_ref().and_then(|_| crate::dock::open_start_hwnd(cx));
    let host = cx.global_mut::<KeysHost>();
    if ROLE.get() == Some(&Role::Dock) { controls(host, visible, prompt); }
    let beat = host.service.heartbeat(fullscreen);
    if let Some(session) = &mut host.diagnostic {
        if session.launcher.report(dock_start).is_some() {
            let eligible = !host.log_only && host.service.shared().is_some_and(|s| s.win_on() && s.combos_on());
            rf_win::start_trace::record(format_args!("RFSTART paired eligible={eligible} passive=true"));
        }
        let periodic = session.beats % 2 == 0;
        let cooldown = host.service.cooldown_ms();
        session.beats += 1;
        let installed = host.service.installed();
        if let Some(shared) = host.service.shared() {
            shared.start_trace.enable(true);
            let counts = shared.start_trace.drain();
            if periodic || counts != [0; 8] || matches!(beat, Beat::Reinstalled(_)) {
                let [down, up, stale, cleared, taken, forwarded, masked, refused] = counts;
                let elevated = rf_win::single_instance::foreground_elevated();
                let canary = host.service.canary_count();
                let switcher = shared.alt_on();
                let callbacks = shared.hook_events();
                let role = ROLE.get();
                rf_win::start_trace::record(format_args!("RFSTART role={role:?} hook={installed} callbacks={callbacks} canary={canary} switcher={switcher} state={beat:?} cooldown_ms={cooldown} fullscreen={fullscreen} elevated={elevated:?} win={} search={} shell={} log_only={} down={down} up={up} stale={stale} cleared={cleared} taken={taken} passed={forwarded} masked={masked} refused={refused}", shared.win_on(), shared.search_on(), shared.combos_on(), shared.log_only()));
            }
        } else if periodic {
            rf_win::start_trace::record(format_args!("RFSTART hook={installed} state={beat:?} no shared layer"));
        }
    }
    if matches!(beat, Beat::GaveUp) {
        log::debug!("keys: the layer has given up");
    }
    true
}

fn on_posted(p: Posted, trial: bool, cx: &mut App) {
    if trial {
        if p != Posted::Lost && rf_win::shortcut_trial::state() != rf_win::shortcut_trial::State::Active { return; }
        rf_win::start_trace::record(format_args!("RFSTART source=admin-trial"));
    }
    let Some((log_only, shared)) = cx.try_global::<KeysHost>().and_then(|h| h.service.shared().map(|s| (h.log_only, s))) else { return };
    if cx.global::<KeysHost>().diagnostic.is_some() {
        let stage = match p {
            Posted::Chord { effect: Effect::Open { .. }, .. } => Some("switcher-open"),
            Posted::Chord { effect: Effect::Choose, .. } => Some("switcher-choose"),
            Posted::Chord { effect: Effect::Cancel, .. } => Some("switcher-cancel"),
            Posted::StartTap => Some("tap-dispatch"),
            Posted::StartHandoff => Some("fallback-dispatch"),
            Posted::WinCombo(Combo::Search) => Some("search-dispatch"),
            Posted::WinCombo(Combo::Explorer) => Some("files-dispatch"),
            _ => None,
        };
        if let Some(stage) = stage {
            trace_focus(stage, 0);
        }
    }
    // A newer command supersedes any pending handoff.
    cx.global_mut::<KeysHost>().handoff = None;
    let mut actions = GpuiActions { cx, trial, shared: shared.clone() };
    handle(p, log_only, &shared, &mut actions);
}

#[cfg(test)]
mod win_e_tests {
    use super::{Role, win_e_wanted};

    #[test]
    fn search_has_a_handler_without_explorer_and_respects_opt_in_beside_it() {
        assert!(super::search_wanted(true, true, false));
        assert!(!super::search_wanted(true, false, false));
        assert!(super::search_wanted(true, false, true));
        assert!(!super::search_wanted(false, true, true));
    }

    #[test]
    fn only_the_native_start_host_can_trigger_a_handoff() {
        use std::path::Path;
        assert!(super::native_start_host(Some(Path::new("Windows/STARTMENUEXPERIENCEHOST.EXE"))));
        assert!(super::native_start_host(Some(Path::new("Windows/SearchHost.exe"))));
        for other in ["cmd.exe", "FakeSearchHost.exe", "StartMenuExperienceHost.exe/app.exe"] {
            assert!(!super::native_start_host(Some(Path::new(other))));
        }
        assert!(!super::native_start_host(None));
    }

    #[test]
    fn win_e_is_taken_by_one_process_only_and_only_for_the_default_file_manager() {
        assert!(!win_e_wanted(Role::Dock, false, true) && !win_e_wanted(Role::Main, false, false), "not the default file manager: never");
        assert!(win_e_wanted(Role::Dock, true, true), "the dock runs: the dock takes it");
        assert!(!win_e_wanted(Role::Main, true, true), "... and the file manager leaves it to the dock");
        assert!(win_e_wanted(Role::Main, true, false), "no dock: the file manager takes it");
        // the Dock switched on but its process gone: the file manager acts as if there were none
        assert!(!super::dock_in_charge(Role::Main, true, false) && super::dock_in_charge(Role::Main, true, true));
        assert!(super::dock_in_charge(Role::Dock, true, false), "the dock itself never waits for itself");
        assert!(!super::dock_in_charge(Role::Main, false, true));
    }
}

#[cfg(test)]
mod tests {
    // (explicit names: `super::*` would bring in the toolkit's own `test` attribute, which replaces the standard one)
    use super::{Actions, Settings, clip_panel_takes, combos_wanted, handle, log_only_from, ready_line, wanted, windows_switcher_takes_full_screen};
    use rf_win::shellhost::input_panel::View;
    use rf_win::switcher::chord::{Effect, Scope};
    use rf_win::winkey::fakes::FakeCanary;
    use rf_win::winkey::{ClipKey, Combo, Deliver, KeyService, Posted, Shared};
    use std::sync::Arc;
    use std::time::Duration;
    use rf_win::switcher::chord::Dir;
    use rf_win::switcher::hook::{FakeFeed, LLKHF_ALTDOWN, VK_LMENU, VK_TAB};
    use rf_win::winkey::fakes::{FakeMask, FakeProbe};
    use rf_win::winkey::{Clock, KeyProbe};

    #[derive(Default)]
    struct Fake {
        started: u32,
        windows_started: u32,
        /// Whether our Start panel can open.
        start_works: bool,
        opened: Vec<(Scope, bool, u16)>,
        applied: Vec<Effect>,
        closed: u32,
        lines: Vec<String>,
        can_open: bool,
        switcher_up: bool,
        files: u32,
        desktops: u32,
        runs: u32,
        settings: u32,
        run_works: bool,
        quick_searches: u32,
        task_views: u32,
        snips: u32,
        input_panels: Vec<View>,
        clip_keys: Vec<ClipKey>,
        layouts: u32,
        apps: Vec<u8>,
        searches: u32,
    }

    impl Actions for Fake {
        fn toggle_start(&mut self) -> bool {
            self.started += 1;
            self.start_works
        }
        fn windows_start(&mut self) {
            self.windows_started += 1;
        }
        fn open_switcher(&mut self, scope: Scope, backwards: bool, seq: u16) -> bool {
            self.opened.push((scope, backwards, seq));
            self.switcher_up = self.can_open;
            self.can_open
        }
        fn open_files_window(&mut self) {
            self.files += 1;
        }
        fn show_desktop(&mut self) {
            self.desktops += 1;
        }
        fn open_run_dialog(&mut self) -> bool {
            self.runs += 1;
            self.run_works
        }
        fn open_quick_search(&mut self) {
            self.quick_searches += 1;
        }
        fn open_system_menu(&mut self) -> bool {
            true
        }
        fn open_task_view(&mut self) -> bool {
            self.task_views += 1;
            true
        }

        fn open_windows_settings(&mut self) {
            self.settings += 1;
        }
        fn dock_app(&mut self, n: u8) {
            self.apps.push(n);
        }
        fn start_snip(&mut self) {
            self.snips += 1;
        }
        fn show_input_panel(&mut self, view: View) {
            self.input_panels.push(view);
        }
        fn clip_key(&mut self, key: ClipKey) {
            self.clip_keys.push(key);
        }
        fn next_layout(&mut self) {
            self.layouts += 1;
        }
        fn open_search(&mut self) -> bool {
            self.searches += 1;
            true
        }
        fn toggle_control_centre(&mut self) -> bool {
            true
        }
        fn toggle_notifications(&mut self) -> bool {
            true
        }
        fn apply(&mut self, effect: Effect) {
            self.applied.push(effect);
        }
        fn close_switcher(&mut self) -> bool {
            self.closed += 1;
            std::mem::take(&mut self.switcher_up)
        }
        fn log(&mut self, line: &str) {
            self.lines.push(line.to_string());
        }
    }

    fn shared() -> Shared {
        Shared::new(Arc::new(Clock::manual()), false)
    }

    #[test]
    fn clip_panel_needs_shell_mode() {
        use rf_win::shellhost::ShellMode;
        // on, shell mode, Windows key switch on: ours, for the clipboard view only
        assert!(clip_panel_takes(View::Clipboard, true, true, Some(ShellMode::Shell)));
        assert!(!clip_panel_takes(View::Emoji, true, true, Some(ShellMode::Shell)), "Win+. stays Windows'");
        // switch off, or the Windows key switch off, or Explorer is the shell (or not known yet): Windows' panel
        assert!(!clip_panel_takes(View::Clipboard, false, true, Some(ShellMode::Shell)));
        assert!(!clip_panel_takes(View::Clipboard, true, false, Some(ShellMode::Shell)));
        assert!(!clip_panel_takes(View::Clipboard, true, true, None));
        assert!(!clip_panel_takes(View::Clipboard, true, true, Some(ShellMode::Beside)));
    }

    #[test]
    fn a_clip_key_post_reaches_the_panel_and_respects_log_only() {
        let mut actions = Fake::default();
        let shared = shared();
        handle(Posted::ClipKey(ClipKey::Down), true, &shared, &mut actions);
        assert!(actions.clip_keys.is_empty(), "log only opens and moves nothing");
        handle(Posted::ClipKey(ClipKey::Down), false, &shared, &mut actions);
        handle(Posted::ClipKey(ClipKey::Enter), false, &shared, &mut actions);
        assert_eq!(actions.clip_keys, vec![ClipKey::Down, ClipKey::Enter]);
    }

    #[test]
    fn input_panel_posts_keep_the_requested_view_and_respect_log_only() {
        let mut actions = Fake::default();
        let shared = shared();
        for view in [View::Emoji, View::Clipboard] {
            let post = Posted::WinCombo(Combo::InputPanel(view));
            handle(post, true, &shared, &mut actions);
            assert!(actions.lines.last().unwrap().starts_with(view.shortcut()));
        }
        assert!(actions.input_panels.is_empty());

        for view in [View::Emoji, View::Clipboard] {
            handle(Posted::WinCombo(Combo::InputPanel(view)), false, &shared, &mut actions);
        }
        assert_eq!(actions.input_panels, [View::Emoji, View::Clipboard]);
    }

    #[test]
    fn both_layers_come_with_the_dock_switch_unless_their_own_values_hold_them_off() {
        let d = Settings::default();
        assert_eq!(wanted(&d), (false, false), "the dock is off: no hook");
        assert_eq!(wanted(&Settings::parse_lenient_pub("theme = \"dark\"\n").unwrap()), (false, false));
        let on = Settings { dock_enabled: true, ..Default::default() };
        assert_eq!(wanted(&on), (true, true));
        let text = toml::to_string(&on).unwrap();
        let back = Settings::parse_lenient_pub(&text).unwrap();
        assert_eq!(wanted(&back), (true, true));
        // wrong values hold the layer off (a typo must not install a keyboard hook); a false does too
        assert_eq!(wanted(&Settings::parse_lenient_pub("dock_enabled = true\nshell_win_key = \"evet\"\nshell_own_switcher = 3\n").unwrap()), (false, false));
        let own_off = Settings { dock_enabled: true, shell_win_key: true, dock_own_start: false, ..Default::default() };
        assert!(!wanted(&own_off).0, "our Start off: the Windows key is Windows' own (issue 155)");
        let one = Settings { dock_enabled: true, shell_win_key: false, ..Default::default() };
        assert_eq!(wanted(&one), (false, true));
        // the file an older build saved: every part false, the dock on: no hook is installed by the update
        let old = Settings::parse_lenient_pub("dock_enabled = true\nshell_win_key = false\nshell_own_switcher = false\n").unwrap();
        assert_eq!(wanted(&old), (false, false));
    }

    #[test]
    fn only_a_one_switches_log_only_mode_on() {
        assert!(log_only_from(Some("1")));
        assert!(log_only_from(Some(" 1 ")));
        assert!(!log_only_from(Some("0")));
        assert!(!log_only_from(Some("true")));
        assert!(!log_only_from(Some("")));
        assert!(!log_only_from(None));
    }

    #[test]
    fn a_tap_toggles_the_start_panel_and_says_so() {
        let mut f = Fake { start_works: true, ..Default::default() };
        handle(Posted::StartTap, false, &shared(), &mut f);
        assert_eq!((f.started, f.windows_started), (1, 0));
        assert_eq!(f.lines, vec!["start: toggled"]);
    }

    #[test]
    fn a_tap_whose_panel_could_not_open_asks_windows_for_its_start_and_does_not_say_toggled() {
        // the mask key had already kept Windows' Start shut for this tap
        let mut f = Fake { start_works: false, ..Default::default() };
        handle(Posted::StartTap, false, &shared(), &mut f);
        assert_eq!((f.started, f.windows_started), (1, 1));
        assert_eq!(f.lines, vec!["start: our panel could not be opened; Windows' Start was asked for"]);
    }

    #[test]
    fn in_log_only_mode_nothing_is_done_and_the_lines_say_would() {
        let mut f = Fake::default();
        let s = shared();
        handle(Posted::StartTap, true, &s, &mut f);
        handle(Posted::Chord { effect: Effect::Open { scope: Scope::AllWindows, backwards: false }, seq: 1 }, true, &s, &mut f);
        handle(Posted::Chord { effect: Effect::Step { backwards: false }, seq: 1 }, true, &s, &mut f);
        handle(Posted::Chord { effect: Effect::Choose, seq: 1 }, true, &s, &mut f);
        handle(Posted::Chord { effect: Effect::Cancel, seq: 1 }, true, &s, &mut f);
        handle(Posted::Lost, true, &s, &mut f);
        assert_eq!((f.started, f.windows_started, f.opened.len(), f.applied.len(), f.closed), (0, 0, 0, 0, 0), "log-only opens, toggles and applies nothing");
        assert!(f.lines.iter().all(|l| l.contains("would")), "{:?}", f.lines);
        assert_eq!(f.lines.len(), 4);
        assert_eq!(s.take_reset(), None, "and gives nothing up");
    }

    #[test]
    fn the_chord_opens_the_switcher_then_drives_it() {
        let mut f = Fake { can_open: true, ..Default::default() };
        let s = shared();
        handle(Posted::Chord { effect: Effect::Open { scope: Scope::ThisApp, backwards: true }, seq: 4 }, false, &s, &mut f);
        assert_eq!(f.opened, vec![(Scope::ThisApp, true, 4)]);
        handle(Posted::Chord { effect: Effect::Step { backwards: false }, seq: 4 }, false, &s, &mut f);
        handle(Posted::Chord { effect: Effect::Move(Dir::Left), seq: 4 }, false, &s, &mut f);
        handle(Posted::Chord { effect: Effect::Choose, seq: 4 }, false, &s, &mut f);
        assert_eq!(f.applied, vec![Effect::Step { backwards: false }, Effect::Move(Dir::Left), Effect::Choose]);
        assert_eq!(f.lines, vec!["switcher: opened", "switcher: chose"]);
        assert_eq!(s.take_reset(), None);
    }

    #[test]
    fn a_switcher_that_could_not_be_opened_gives_the_chord_up_at_once() {
        let mut f = Fake { can_open: false, ..Default::default() };
        let s = shared();
        handle(Posted::Chord { effect: Effect::Open { scope: Scope::AllWindows, backwards: false }, seq: 9 }, false, &s, &mut f);
        assert_eq!(s.take_reset(), Some(rf_win::winkey::shared::Reset { seq: 9, give_up: true }));
        assert_eq!(f.lines, vec!["switcher: could not be opened; the chord was given up"]);
    }

    #[test]
    fn a_layer_that_lost_track_closes_the_switcher_only_if_one_is_open() {
        let mut f = Fake { switcher_up: true, ..Default::default() };
        let s = shared();
        handle(Posted::Lost, false, &s, &mut f);
        assert_eq!(f.lines, vec!["switcher: closed (the keyboard layer lost track of the chord)"]);
        handle(Posted::Lost, false, &s, &mut f);
        assert_eq!(f.closed, 2);
        assert_eq!(f.lines.len(), 1, "no switcher was open the second time: nothing to say");
    }

    #[test]
    fn no_log_line_names_a_key() {
        // every line this module can write, from the code that writes them
        let src = include_str!("keylayer.rs");
        let code: String = src.split("#[cfg(test)]").next().unwrap_or(src).lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for stmt in code.split("a.log(").skip(1).chain(code.split("log::").skip(1)) {
            let line = stmt.split(';').next().unwrap_or("");
            for banned in ["vk", "scan", "flags", "Key::", "RawKey", "KeyInput", "{p", "{effect", "{:?}"] {
                assert!(!line.contains(banned), "a log line mentions `{banned}`: {line}");
            }
        }
    }

    /// The whole path but the window: the real service over a fake feed, its posts into `handle`, a fake in place of GPUI.
    struct SharedProbe(Arc<FakeProbe>);
    impl KeyProbe for SharedProbe {
        fn down(&self, vk: u32) -> bool {
            self.0.down(vk)
        }
    }

    #[test]
    fn alt_tab_through_the_service_the_dispatcher_and_the_handler_opens_chooses_and_masks() {
        let got: Arc<parking_lot::Mutex<Vec<Posted>>> = Default::default();
        let g = got.clone();
        let deliver: Deliver = Arc::new(move |p| g.lock().push(p));
        let clock = Arc::new(Clock::manual());
        clock.set(50);
        let mask = Arc::new(FakeMask::default());
        let mut svc = KeyService::new(FakeFeed::default(), mask.clone(), Box::new(SharedProbe(Arc::new(FakeProbe::default()))), Box::new(FakeCanary::default()), deliver, clock, false);
        svc.set_wanted(false, true).unwrap();
        let shared = svc.shared().unwrap();
        let f = svc.feed_mut();
        f.push_raw(VK_LMENU, 0x38, LLKHF_ALTDOWN, true);
        assert!(f.push_raw(VK_TAB, 0x0F, LLKHF_ALTDOWN, true));
        f.push_raw(VK_TAB, 0x0F, LLKHF_ALTDOWN, false);
        f.push_raw(VK_LMENU, 0x38, 0, false);
        for _ in 0..400 {
            if got.lock().len() >= 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let posts = got.lock().clone();
        let mut fake = Fake { can_open: true, ..Default::default() };
        for p in posts {
            handle(p, false, &shared, &mut fake);
        }
        assert_eq!(fake.opened.len(), 1);
        assert_eq!(fake.applied, vec![Effect::Choose]);
        assert_eq!(mask.sent(), 1, "the Alt release was masked");
    }

    #[test]
    fn when_the_switcher_cannot_open_the_next_tab_goes_to_windows_through_the_whole_path() {
        let got: Arc<parking_lot::Mutex<Vec<Posted>>> = Default::default();
        let g = got.clone();
        let deliver: Deliver = Arc::new(move |p| g.lock().push(p));
        let clock = Arc::new(Clock::manual());
        clock.set(50);
        let mut svc = KeyService::new(FakeFeed::default(), Arc::new(FakeMask::default()), Box::new(SharedProbe(Arc::new(FakeProbe::default()))), Box::new(FakeCanary::default()), deliver, clock, false);
        svc.set_wanted(true, true).unwrap();
        let shared = svc.shared().unwrap();
        svc.feed_mut().push_raw(VK_LMENU, 0x38, LLKHF_ALTDOWN, true);
        assert!(svc.feed_mut().push_raw(VK_TAB, 0x0F, LLKHF_ALTDOWN, true), "swallowed first");
        for _ in 0..400 {
            if !got.lock().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let first = got.lock()[0];
        let mut fake = Fake { can_open: false, ..Default::default() };
        handle(first, false, &shared, &mut fake);
        svc.feed_mut().push_raw(VK_TAB, 0x0F, LLKHF_ALTDOWN, false);
        assert!(!svc.feed_mut().push_raw(VK_TAB, 0x0F, LLKHF_ALTDOWN, true), "given up: the next Tab is Windows'");
    }

    #[test]
    fn the_keyboard_layer_calls_no_window_function_of_its_own() {
        // the file asks the switcher and the dock for everything, and never touches a window handle or a hook itself
        let src = include_str!("keylayer.rs");
        let code: String = src.split("#[cfg(test)]").next().unwrap_or(src).lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        for banned in ["SetWindowsHookEx", "SendInput", "RegisterHotKey", "SetWindowPos", "ShowWindow", "PostMessage", "SendMessage"] {
            assert!(!code.contains(banned), "{banned}");
        }
    }

    #[test]
    fn win_e_opens_a_file_window_and_win_d_shows_the_desktop_and_each_says_so() {
        let mut f = Fake::default();
        handle(Posted::WinCombo(rf_win::winkey::Combo::Explorer), false, &shared(), &mut f);
        handle(Posted::WinCombo(rf_win::winkey::Combo::Desktop), false, &shared(), &mut f);
        assert_eq!((f.files, f.desktops), (1, 1));
        assert_eq!(f.lines, vec!["win+e: opened a file window", "win+d: show desktop toggled"]);
    }

    #[test]
    fn win_space_switches_the_layout_and_nothing_in_log_only_mode() {
        let mut f = Fake::default();
        handle(Posted::WinCombo(rf_win::winkey::Combo::NextLayout), true, &shared(), &mut f);
        assert_eq!(f.layouts, 0);
        assert!(f.lines.last().unwrap().contains("would"));
        handle(Posted::WinCombo(rf_win::winkey::Combo::NextLayout), false, &shared(), &mut f);
        assert_eq!(f.layouts, 1);
    }

    #[test]
    fn win_shift_s_starts_the_screen_snip_and_says_so() {
        let mut f = Fake::default();
        handle(Posted::WinCombo(rf_win::winkey::Combo::Snip), false, &shared(), &mut f);
        assert_eq!((f.snips, f.files, f.desktops), (1, 0, 0));
        assert_eq!(f.lines, vec!["win+shift+s: screen snip started"]);
    }

    #[test]
    fn win_r_opens_the_run_dialog_or_falls_back_to_quick_search() {
        let mut ok = Fake { run_works: true, ..Default::default() };
        handle(Posted::WinCombo(rf_win::winkey::Combo::Run), false, &shared(), &mut ok);
        assert_eq!((ok.runs, ok.quick_searches), (1, 0));
        assert_eq!(ok.lines, vec!["win+r: opened the Run dialog"]);

        let mut fb = Fake { run_works: false, ..Default::default() };
        handle(Posted::WinCombo(rf_win::winkey::Combo::Run), false, &shared(), &mut fb);
        assert_eq!((fb.runs, fb.quick_searches), (1, 1));
        assert_eq!(fb.lines, vec!["win+r: Windows' Run dialog could not be opened; quick search was opened"]);
    }

    #[test]
    fn win_i_opens_windows_settings_and_nothing_in_log_only_mode() {
        let mut f = Fake::default();
        handle(Posted::WinCombo(rf_win::winkey::Combo::Settings), true, &shared(), &mut f);
        assert_eq!(f.settings, 0);
        assert!(f.lines.last().unwrap().contains("would"));
        handle(Posted::WinCombo(rf_win::winkey::Combo::Settings), false, &shared(), &mut f);
        assert_eq!(f.settings, 1);
        assert_eq!(f.lines.last().unwrap(), "win+i: opened Windows Settings");
    }

    #[test]
    fn win_s_opens_the_docks_search_and_says_so() {
        let mut f = Fake::default();
        handle(Posted::WinCombo(rf_win::winkey::Combo::Search), false, &shared(), &mut f);
        assert_eq!((f.searches, f.snips), (1, 0));
        assert_eq!(f.lines, vec!["win+s: the dock's search"]);
        let mut f = Fake::default();
        handle(Posted::WinCombo(rf_win::winkey::Combo::Search), true, &shared(), &mut f);
        assert_eq!(f.searches, 0, "log only: nothing opens");
    }

    #[test]
    fn win_a_and_win_n_open_the_docks_panels_and_say_so() {
        let mut f = Fake::default();
        handle(Posted::WinCombo(rf_win::winkey::Combo::ControlCentre), false, &shared(), &mut f);
        handle(Posted::WinCombo(rf_win::winkey::Combo::Notifications), false, &shared(), &mut f);
        assert_eq!(f.lines, vec!["win+a: the dock's control centre", "win+n: the dock's notifications"]);
        let mut f = Fake::default();
        handle(Posted::WinCombo(rf_win::winkey::Combo::ControlCentre), true, &shared(), &mut f);
        handle(Posted::WinCombo(rf_win::winkey::Combo::Notifications), true, &shared(), &mut f);
        assert_eq!(f.lines, vec!["win+a: would open the dock's control centre (log only)", "win+n: would open the dock's notifications (log only)"]);
    }

    #[test]
    fn in_log_only_mode_the_chords_open_and_toggle_nothing() {
        let mut f = Fake::default();
        handle(Posted::WinCombo(rf_win::winkey::Combo::Explorer), true, &shared(), &mut f);
        handle(Posted::WinCombo(rf_win::winkey::Combo::Desktop), true, &shared(), &mut f);
        handle(Posted::WinCombo(rf_win::winkey::Combo::Run), true, &shared(), &mut f);
        handle(Posted::WinCombo(rf_win::winkey::Combo::Snip), true, &shared(), &mut f);
        assert_eq!((f.files, f.desktops, f.runs, f.quick_searches, f.snips), (0, 0, 0, 0, 0));
        assert!(f.lines.iter().all(|l| l.contains("would")), "{:?}", f.lines);
    }

    #[test]
    fn the_chords_are_ours_only_with_the_switch_on_and_no_explorer_as_the_shell() {
        use rf_win::shellhost::ShellMode::{Beside, Shell};
        assert!(combos_wanted(true, Some(Shell)));
        assert!(!combos_wanted(true, Some(Beside)), "Explorer answers them itself");
        assert!(!combos_wanted(true, None), "the host has not looked yet: left to Windows");
        assert!(!combos_wanted(false, Some(Shell)), "the switch is off");
    }

    #[test]
    fn an_exclusive_full_screen_program_keeps_alt_tab_for_windows_only_while_explorer_is_there() {
        use rf_win::shellhost::ShellMode::{Beside, Shell};
        assert!(windows_switcher_takes_full_screen(true, Some(Beside)), "Explorer's switcher takes an exclusive full-screen program out of full screen");
        assert!(windows_switcher_takes_full_screen(true, None), "the host has not looked yet: left to Windows, as before");
        assert!(!windows_switcher_takes_full_screen(true, Some(Shell)), "as the shell nothing else answers Alt+Tab: ours opens");
        assert!(!windows_switcher_takes_full_screen(false, Some(Beside)) && !windows_switcher_takes_full_screen(false, Some(Shell)), "a borderless full-screen window (not exclusive) never takes Alt+Tab for Windows");
    }

    #[test]
    fn the_ready_line_says_what_each_key_does_and_names_no_key_code() {
        assert_eq!(ready_line(true, false, true, false), "keys: ready - a tap of the Windows key opens our Start panel; Win+E opens a file window, Win+D shows the desktop, Win+R opens Run, Win+Shift+S starts the screen snip, and Win+. and Win+V ask for the Windows input panel");
        assert_eq!(ready_line(true, true, false, false), "keys: ready - a tap of the Windows key opens our Start panel; Win+E, Win+D, Win+R, Win+Shift+S, Win+. and Win+V are left to Explorer; Alt+Tab opens our switcher");
        assert_eq!(ready_line(false, true, false, true), "keys: ready - Alt+Tab opens our switcher (log only: nothing is swallowed, sent or opened)");
    }
}
