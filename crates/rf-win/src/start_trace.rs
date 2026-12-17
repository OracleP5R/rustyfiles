//! Opt-in launcher observation. Out-of-context WinEvents run on the installing
//! message-loop thread. Only fixed labels leave this module; no titles or paths.
use std::cell::RefCell;
use std::collections::VecDeque;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CLOAKED, EVENT_OBJECT_HIDE, EVENT_OBJECT_SHOW, EVENT_OBJECT_UNCLOAKED,
    EVENT_SYSTEM_FOREGROUND, GA_ROOT, GetAncestor, GetClassNameW, GetWindowThreadProcessId,
    IsWindowVisible, WINEVENT_OUTOFCONTEXT,
};

// Session-only, separate from the rotating application log and RUST_LOG.
static OUTPUT: parking_lot::Mutex<Option<(std::fs::File, std::time::Instant)>> = parking_lot::Mutex::new(None);

pub fn begin(path: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() { std::fs::create_dir_all(parent)?; }
    let file = std::fs::File::create(path)?;
    *OUTPUT.lock() = Some((file, std::time::Instant::now()));
    Ok(())
}

pub fn record(args: std::fmt::Arguments<'_>) {
    use std::io::Write;
    if let Some((file, since)) = OUTPUT.lock().as_mut() {
        let _ = writeln!(file, "+{}ms {args}", since.elapsed().as_millis());
    }
}

pub fn finish() {
    *OUTPUT.lock() = None;
}

/// Explicit one-shot mode. No normal shell startup, IPC, file writes or input
/// suppression. The canary only increments a counter and forwards the event.
pub fn privilege_probe() {
    use crate::single_instance::{foreground_elevated, integrity_rid, notice};
    use crate::switcher::hook::CanaryHook;
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDOK, MB_OKCANCEL, MB_ICONINFORMATION};
    use windows::core::w;
    let consent = unsafe {
        MessageBoxW(None, w!("Count keyboard callbacks for 30 seconds? No key values are read. After OK, click an ordinary window, then an administrator window. Tap Ctrl three times in each. A summary will appear automatically."),
            w!("RustyFiles - one-time delivery test"), MB_OKCANCEL | MB_ICONINFORMATION)
    };
    if consent != IDOK { return; }
    let mut hook = CanaryHook::new();
    if hook.start().is_err() {
        notice("RustyFiles", "Could not start the callback counter.");
        return;
    }
    let mut groups = [[0u64; 2]; 3];
    let start = Instant::now();
    let mut previous = hook.events();
    let mut front = crate::window::foreground();
    while start.elapsed() < Duration::from_secs(30) {
        std::thread::sleep(Duration::from_millis(100));
        let count = hook.events();
        let now = crate::window::foreground();
        let group = if front != now || now == 0 { 2 } else {
            match foreground_elevated() { Some(false) => 0, Some(true) => 1, None => 2 }
        };
        groups[group][0] += 1;
        groups[group][1] += count.saturating_sub(previous);
        previous = count;
        front = now;
    }
    hook.stop();
    let mut report = format!("Probe elevated: {:?}   Integrity RID: {:?}\n\n", crate::single_instance::elevation_of(None), integrity_rid(None));
    for (label, [samples, events]) in ["Ordinary", "Elevated", "Transition/unknown"].into_iter().zip(groups) {
        report.push_str(&format!("{label}: {events} callbacks / {samples} samples\n"));
    }
    report.push_str("\nCounter stopped. Ctrl+C copies this summary.");
    notice("RustyFiles - delivery results", &report);
}

const LIMIT: usize = 256;
#[derive(Default)]
struct Pending {
    events: VecDeque<(u32, u32, isize, u32)>,
    dropped: usize,
}
thread_local! { static PENDING: RefCell<Pending> = RefCell::default(); }

unsafe extern "system" fn event(_: HWINEVENTHOOK, kind: u32, hwnd: HWND, object: i32, child: i32, _: u32, tick: u32) {
    if object != 0 || child != 0 || hwnd.is_invalid() || unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    let _ = PENDING.try_with(|cell| {
        let Ok(mut pending) = cell.try_borrow_mut() else { return };
        if pending.events.len() >= LIMIT {
            pending.dropped = pending.dropped.saturating_add(1);
        } else {
            pending.events.push_back((tick, kind, hwnd.0 as isize, pid));
        }
    });
}

fn category(name: &str) -> &'static str {
    for (exe, label) in [
        ("StartMenuExperienceHost.exe", "start"), ("SearchHost.exe", "search"),
        ("SearchApp.exe", "search-app"), ("SearchUI.exe", "search-ui"),
        ("ShellExperienceHost.exe", "shell"), ("explorer.exe", "explorer"),
        ("ApplicationFrameHost.exe", "frame"), ("sihost.exe", "shell-infrastructure"),
        ("rustyfiles.exe", "rustyfiles"),
    ] {
        if name.eq_ignore_ascii_case(exe) { return label; }
    }
    "other"
}

fn class_group(name: &str) -> &'static str {
    match name {
        "Windows.UI.Core.CoreWindow" => "core",
        "ApplicationFrameWindow" => "frame",
        "XamlExplorerHostIslandWindow" => "xaml",
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => "taskbar",
        "Progman" | "WorkerW" => "desktop",
        "Windows.UI.Composition.DesktopWindowContentBridge" => "bridge",
        _ => "other",
    }
}

// Correlate the three events observed on Windows 11. Never act on a
// Search-only activation, startup SHOW, or stale/recycled window handles.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Surface(isize, u32);
impl Surface {
    fn current(self) -> bool {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(HWND(self.0 as *mut _), Some(&mut pid)) };
        pid != 0 && pid == self.1
    }
    fn shown(self) -> Option<bool> {
        use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
        if !self.current() { return None; }
        let h = HWND(self.0 as *mut _);
        if !unsafe { IsWindowVisible(h) }.as_bool() { return Some(false); }
        let mut cloak = 0u32;
        unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloak as *mut _ as *mut _, 4) }.ok()?;
        Some(cloak == 0)
    }
}

#[derive(Default)]
struct Sequence {
    previous: Surface,
    origin: Surface,
    search: Surface,
    start: Surface,
    tick: u32,
    paired: bool,
}

impl Sequence {
    fn observe(&mut self, tick: u32, kind: u32, window: Surface, host: &str, core: bool) {
        if kind == EVENT_SYSTEM_FOREGROUND {
            let prior = self.previous;
            *self = Self { previous: window, ..Default::default() };
            if host == "search" && core {
                self.origin = prior;
                self.search = window;
                self.tick = tick;
            }
        } else if matches!(kind, EVENT_OBJECT_CLOAKED | EVENT_OBJECT_HIDE) && (window == self.start || window == self.search) {
            self.search = Surface::default();
        } else if core && kind == EVENT_OBJECT_UNCLOAKED && self.search.0 != 0 && tick.wrapping_sub(self.tick) <= 120 {
            if host == "start" { self.start = window; }
            if window == self.search { self.paired = true; }
        }
    }

    fn take(&mut self, now: u32) -> Option<Redirect> {
        if self.search.0 == 0 || !self.paired || self.start.0 == 0 || now.wrapping_sub(self.tick) > 500 { return None; }
        let search = std::mem::take(&mut self.search);
        Some(Redirect { origin: self.origin, start: self.start, search, tick: self.tick })
    }
}

pub struct Redirect { origin: Surface, start: Surface, search: Surface, tick: u32 }
impl Redirect {
    /// Called outside the GPUI borrow. Request focus normally; do not force
    /// activation, hide system windows, synthesize input or retry a refusal.
    pub fn request(&self) -> Option<u32> {
        use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow};
        if !self.origin.current() || crate::single_instance::elevation_of(Some(self.origin.1)) != Some(true) {
            record(format_args!("RFSTART redirect skipped: no verified elevated origin"));
            return None;
        }
        let hwnd = HWND(self.origin.0 as *mut _);
        let stamp = crate::window::last_input_stamp()?;
        if stamp.wrapping_sub(self.tick) as i32 > 0 || self.origin.shown() != Some(true) || unsafe { IsIconic(hwnd) }.as_bool()
            || self.search.shown() != Some(true) || self.start.shown() != Some(true)
            || crate::window::foreground() != self.search.0 || crate::window::last_input_stamp() != Some(stamp) {
            record(format_args!("RFSTART redirect skipped: input, focus or visibility changed"));
            return None;
        }
        let accepted = unsafe { SetForegroundWindow(hwnd) }.as_bool();
        record(format_args!("RFSTART redirect focus request accepted={accepted}"));
        accepted.then_some(stamp)
    }

    pub fn ready(&self, stamp: u32) -> bool {
        self.origin.current() && crate::window::foreground() == self.origin.0 && crate::window::last_input_stamp() == Some(stamp)
            && self.start.shown() == Some(false) && self.search.shown() == Some(false)
    }
}

/// Owned by the dock's short-lived diagnostic session on its UI thread.
pub struct LauncherTrace {
    sequence: Sequence,
    hooks: Vec<HWINEVENTHOOK>,
    windows: Vec<(isize, u32)>,
    start_tick: u32,
}

impl LauncherTrace {
    pub fn install() -> Self {
        let start_tick = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
        let mut hooks = Vec::new();
        for (label, first, last) in [
            ("foreground", EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            ("visibility", EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
            ("cloak", EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ] {
            let h = unsafe { SetWinEventHook(first, last, None, Some(event), 0, 0, WINEVENT_OUTOFCONTEXT) };
            let active = !h.is_invalid();
            record(format_args!("RFSTART observer={label} active={active}"));
            if active { hooks.push(h); }
        }
        Self { sequence: Sequence::default(), hooks, windows: Vec::new(), start_tick }
    }

    /// Resolve the queued windows outside the callback. State is sampled at
    /// drain time, not necessarily at event time. Ignore recycled handles.
    pub fn report(&mut self, dock_start: Option<isize>) -> Option<Redirect> {
        let pending = PENDING.with(|cell| cell.take());
        if pending.dropped != 0 { self.sequence = Sequence::default(); record(format_args!("RFSTART dropped={}", pending.dropped)); }
        for (tick, kind, raw, pid) in pending.events {
            let hwnd = HWND(raw as *mut _);
            let mut now = 0;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut now)) };
            let ms = tick.wrapping_sub(self.start_tick);
            if pid == 0 || pid != now {
                if kind == EVENT_SYSTEM_FOREGROUND { self.sequence = Sequence::default(); record(format_args!("RFSTART ms={ms} event=foreground host=gone")); }
                continue;
            }
            let host = if dock_start == Some(raw) {
                "dock-start"
            } else {
                crate::tasklist::exe_of(pid).as_deref().and_then(|p| p.file_name()).and_then(|s| s.to_str()).map(category).unwrap_or("unknown")
            };
            if kind == EVENT_SYSTEM_FOREGROUND {
                let app = crate::tasklist::exe_of(pid).as_deref().and_then(|p| p.file_name()).and_then(|s| s.to_str())
                    .and_then(|exe| ["brave.exe", "cmd.exe", "notepad.exe", "powershell.exe", "pwsh.exe", "taskmgr.exe", "WindowsTerminal.exe", "conhost.exe"]
                        .into_iter().find(|name| name.eq_ignore_ascii_case(exe))).unwrap_or(host);
                let rid = crate::single_instance::integrity_rid(Some(pid));
                let elevated = crate::single_instance::elevation_of(Some(pid));
                let mut buf = [0u16; 128];
                let n = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
                let class = class_group(&String::from_utf16_lossy(&buf[..n]));
                record(format_args!("RFSTART ms={ms} transition={app} rid={rid:?} class={class} elevated={elevated:?}"));
            }
            let action = match kind {
                EVENT_SYSTEM_FOREGROUND => "foreground",
                _ if matches!(host, "other" | "unknown") => continue,
                EVENT_OBJECT_SHOW => "show",
                EVENT_OBJECT_HIDE => "hide",
                EVENT_OBJECT_CLOAKED => "cloak",
                EVENT_OBJECT_UNCLOAKED => "uncloak",
                _ => continue,
            };
            if matches!(host, "other" | "unknown") {
                self.sequence.observe(tick, kind, Surface(raw, pid), host, false);
                record(format_args!("RFSTART ms={ms} event={action} host={host}"));
                continue;
            }
            let token = match self.windows.iter().position(|&pair| pair == (raw, pid)) {
                Some(i) => i + 1,
                None if self.windows.len() < LIMIT => {
                    self.windows.push((raw, pid));
                    self.windows.len()
                }
                None => 0,
            };
            let mut buf = [0u16; 128];
            let n = unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize;
            let class = class_group(&String::from_utf16_lossy(&buf[..n]));
            self.sequence.observe(tick, kind, Surface(raw, pid), host, class == "core");
            let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
            let focused = crate::window::foreground() == raw;
            let (width, height) = crate::window::rect_of(raw).map(|[l,t,r,b]| (r.saturating_sub(l), b.saturating_sub(t))).unwrap_or_default();
            record(format_args!("RFSTART ms={ms} event={action} host={host} surface={token} class={class} size={width}x{height} visible_now={visible} focused_now={focused}"));
        }
        self.sequence.take(unsafe { windows::Win32::System::SystemInformation::GetTickCount() })
    }
}

impl Drop for LauncherTrace {
    fn drop(&mut self) {
        for h in self.hooks.drain(..) { unsafe { let _ = UnhookWinEvent(h); } }
        let _ = PENDING.try_with(|cell| cell.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_stops_writing_and_restarts_cleanly() {
        let path = std::env::temp_dir().join(format!("rf-trace-test-{}.log", std::process::id()));
        begin(&path).unwrap();
        record(format_args!("first"));
        finish();
        record(format_args!("inactive"));
        let first = std::fs::read_to_string(&path).unwrap();
        assert!(first.contains("first") && !first.contains("inactive"));
        begin(&path).unwrap();
        record(format_args!("second"));
        finish();
        let second = std::fs::read_to_string(&path).unwrap();
        assert!(second.contains("second") && !second.contains("first"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn combined_activation_only_once_and_never_search_alone() {
        let mut seq = Sequence::default();
        let search = Surface(6, 1);
        let start = Surface(1, 2);
        seq.observe(100, EVENT_SYSTEM_FOREGROUND, search, "search", true);
        seq.observe(131, EVENT_OBJECT_UNCLOAKED, search, "search", true);
        assert!(seq.take(150).is_none());
        seq.observe(135, EVENT_OBJECT_UNCLOAKED, start, "start", true);
        assert!(seq.take(300).is_some());
        assert!(seq.take(301).is_none());
        seq.observe(400, EVENT_SYSTEM_FOREGROUND, search, "search", true);
        seq.observe(430, EVENT_OBJECT_UNCLOAKED, start, "start", true);
        seq.observe(450, EVENT_OBJECT_UNCLOAKED, search, "search", true);
        seq.observe(500, EVENT_OBJECT_CLOAKED, start, "start", true);
        assert!(seq.take(510).is_none());
    }

    #[test]
    fn only_known_names_and_classes_get_labels() {
        assert_eq!(super::category("SEARCHHOST.EXE"), "search");
        assert_eq!(super::category("StartMenuExperienceHost.exe"), "start");
        assert_eq!(super::category("NotSearchHost.exe"), "other");
        assert_eq!(super::class_group("Windows.UI.Core.CoreWindow"), "core");
        assert_eq!(super::class_group("Private class"), "other");
    }
}
