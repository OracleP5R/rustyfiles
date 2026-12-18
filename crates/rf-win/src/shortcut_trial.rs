//! Opt-in five-minute shortcut trial. The elevated process has no file, launch,
//! settings or shell command interface. It can only report fixed UI actions.
use crate::winkey::{Combo, Deliver, KeyService, Posted, Shared};
use crate::switcher::chord::Effect;
use parking_lot::Mutex;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_ABORTIFHUNG, SMTO_BLOCK, WM_APP};

pub const ARG: &str = "--shortcut-trial";
pub(crate) const MESSAGE: u32 = WM_APP + 24;
const LIMIT: Duration = Duration::from_secs(300);
const LIVE: usize = 16;
const WIN: usize = 1;
const ALT: usize = 2;
const SEARCH: usize = 4;
const FILES: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State { Off, Waiting, Active, Failed }

struct Session {
    cookie: usize,
    deliver: Deliver,
    settings: Arc<Shared>,
    started: Instant,
    last: Option<Instant>,
    failed: bool,
    reset: Option<u16>,
    switching: bool,
}
impl Drop for Session {
    fn drop(&mut self) {
        if self.switching { (self.deliver)(Posted::Lost); }
    }
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn allowed(p: Posted, enabled: usize) -> bool {
    match p {
        Posted::StartTap | Posted::StartHandoff => enabled & WIN != 0,
        Posted::WinCombo(Combo::Search) => enabled & SEARCH != 0,
        Posted::WinCombo(Combo::Explorer) => enabled & FILES != 0,
        Posted::Chord { effect: Effect::Close, .. } => false,
        Posted::Chord { .. } | Posted::Lost => enabled & ALT != 0,
        _ => false,
    }
}

// Called on the ordinary tray thread. No privileged requests flow in reverse.
pub(crate) fn receive(cookie: usize, code: u32) -> isize {
    let mut lock = SESSION.lock();
    let Some(s) = lock.as_mut() else { return 0 };
    if cookie != s.cookie || s.failed || s.started.elapsed() >= LIMIT || s.settings.stale() { return 0; }
    let mut enabled = LIVE;
    if s.settings.win_on() {
        enabled |= WIN;
        if s.settings.search_on() { enabled |= SEARCH; }
    }
    if s.settings.win_e_on() || s.settings.combos_on() { enabled |= FILES; }
    if s.settings.alt_on() && !s.settings.standing_down() { enabled |= ALT; }
    if code == u32::MAX { s.failed = true; return 0; }
    if code == 0 {
        s.last = Some(Instant::now());
    } else if let Some(p) = Posted::decode(code) && allowed(p, enabled) && s.last.is_some() {
        match p {
            Posted::Chord { effect: Effect::Open { .. }, .. } => s.switching = true,
            Posted::Chord { effect: Effect::Cancel | Effect::Choose, .. } | Posted::Lost => s.switching = false,
            _ => {}
        }
        (s.deliver)(p);
    }
    if code == 0 && let Some(seq) = s.reset.take() { enabled |= usize::from(seq) << 8; }
    enabled as isize
}

pub fn switcher_closed(seq: u16) {
    if let Some(s) = SESSION.lock().as_mut() { s.reset = Some(seq); s.switching = false; }
}

pub fn stop() {
    let _ = SESSION.lock().take();
}

pub fn remaining_seconds() -> u64 {
    SESSION.lock().as_ref().filter(|s| !s.failed).map_or(0, |s| LIMIT.saturating_sub(s.started.elapsed()).as_secs())
}

pub fn state() -> State {
    let mut lock = SESSION.lock();
    let Some(s) = lock.as_mut() else { return State::Off };
    if s.started.elapsed() >= LIMIT { *lock = None; return State::Off; }
    if s.last.is_some_and(|t| t.elapsed() > Duration::from_secs(2)) ||
        (s.last.is_none() && s.started.elapsed() > Duration::from_secs(60)) { s.failed = true; }
    if s.failed { State::Failed } else if s.last.is_some() { State::Active } else { State::Waiting }
}

pub fn start(settings: Arc<Shared>, deliver: Deliver) {
    if settings.log_only() { return; }
    let Ok(id) = (unsafe { windows::Win32::System::Com::CoCreateGuid() }) else { return };
    let cookie = id.to_u128() as usize;
    let target = crate::tray::trial_target();
    if cookie == 0 || target == 0 { return; }
    *SESSION.lock() = Some(Session { cookie, deliver, settings, started: Instant::now(), last: None, failed: false, reset: None, switching: false });
    std::thread::spawn(move || {
        if !launch(target, cookie) && let Some(s) = SESSION.lock().as_mut() && s.cookie == cookie { s.failed = true; }
    });
}

fn launch(target: isize, cookie: usize) -> bool {
    use windows::Win32::UI::Shell::{SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{PCWSTR, w};
    use std::os::windows::ffi::OsStrExt;
    let Ok(exe) = std::env::current_exe() else { return false };
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let args: Vec<u16> = format!("{ARG} {target} {cookie}").encode_utf16().chain([0]).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        lpVerb: w!("runas"), lpFile: PCWSTR(file.as_ptr()), lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_SHOWNORMAL.0, ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info).is_ok() }
}

fn exchange(target: isize, cookie: usize, code: u32) -> usize {
    let mut reply = 0;
    unsafe {
        let _ = SendMessageTimeoutW(HWND(target as *mut _), MESSAGE, WPARAM(cookie), LPARAM(code as isize),
            SMTO_ABORTIFHUNG | SMTO_BLOCK, 150, Some(&mut reply));
    }
    reply
}

pub fn run() {
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, IDOK, MB_OKCANCEL, MB_ICONINFORMATION};
    use windows::core::w;
    let mut args = std::env::args().skip(2);
    let Some(target) = args.next().and_then(|v| v.parse::<isize>().ok()) else { return };
    let Some(cookie) = args.next().and_then(|v| v.parse::<usize>().ok()) else { return };
    if target == 0 || cookie == 0 || crate::single_instance::elevation_of(None) != Some(true) { return; }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(HWND(target as *mut _), Some(&mut pid)); }
    let mut class = [0u16; 64];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(HWND(target as *mut _), &mut class) };
    if n <= 0 || String::from_utf16_lossy(&class[..n as usize]) != "rustyfiles.Tray" { return; }
    let Some(path) = crate::tasklist::exe_of(pid) else { return };
    if crate::tasklist::exe_of(std::process::id()).as_ref() != Some(&path) { return; }
    let Some(_role) = crate::single_instance::announce_trial() else { exchange(target, cookie, u32::MAX); return };
    let ok = unsafe { MessageBoxW(None, w!("Try RustyFiles Start, Search, Files and Alt+Tab shortcuts over administrator windows for up to five minutes? Middle-click the tray square to stop. Logging is separate. Authorization is not saved."),
        w!("RustyFiles - administrator shortcut trial"), MB_OKCANCEL | MB_ICONINFORMATION) };
    if ok != IDOK { exchange(target, cookie, u32::MAX); return; }
    let started = Instant::now();
    let mut service = KeyService::system(Arc::new(move |p| {
        // Best effort only: Windows can decline foreground permission. Never
        // grant it globally or to a process supplied by a shortcut message.
        if matches!(p, Posted::StartTap | Posted::WinCombo(Combo::Search) | Posted::Chord { effect: Effect::Choose, .. }) {
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid) };
        }
        if allowed(p, 15) { exchange(target, cookie, p.encode()); }
    }), false);
    // Install only when an elevated application is actually in front.
    let mut last = Instant::now();
    let mut last_high = Instant::now();
    while started.elapsed() < LIMIT {
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(HWND(target as *mut _), Some(&mut owner)); }
        if owner != pid { break; }
        let enabled = exchange(target, cookie, 0);
        if enabled & LIVE == 0 { break; }
        let front = crate::window::foreground();
        let elevated = front != 0 && crate::single_instance::foreground_elevated() == Some(true) && front == crate::window::foreground();
        if elevated { last_high = Instant::now(); }
        if elevated && !service.wanted() {
            service.set_search(enabled & SEARCH != 0);
            service.set_win_e(enabled & FILES != 0);
            if service.set_wanted(enabled & WIN != 0, enabled & ALT != 0).is_err() { break; }
        }
        if let Some(shared) = service.shared() {
            // Keep releases and an in-progress switcher chord intact across a focus change.
            if !elevated && !shared.chord_held() && last_high.elapsed() > Duration::from_millis(350) {
                service.stop();
                continue;
            }
            let reset = (enabled >> 8) as u16;
            if reset != 0 { shared.chord_closed(reset); }
            shared.set_wanted(elevated && enabled & WIN != 0, (elevated || shared.chord_held()) && enabled & ALT != 0);
            shared.set_win_e(elevated && enabled & FILES != 0);
            shared.set_search(elevated && enabled & SEARCH != 0);
            if last.elapsed() >= Duration::from_millis(crate::winkey::HEARTBEAT_EVERY_MS) {
                if matches!(service.heartbeat(false), crate::winkey::Beat::GaveUp) { break; }
                last = Instant::now();
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    service.stop();
    exchange(target, cookie, u32::MAX);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_requires_matching_cookie_and_a_live_dock() {
        let shared = Arc::new(Shared::new(Arc::new(crate::winkey::Clock::manual()), false));
        shared.set_wanted(true, false);
        let (tx, rx) = std::sync::mpsc::channel();
        *SESSION.lock() = Some(Session { cookie: 17, deliver: Arc::new(move |p| { let _ = tx.send(p); }),
            settings: shared.clone(), started: Instant::now(), last: None, failed: false, reset: None, switching: false });
        assert_eq!(receive(17, 0), 0);
        shared.beat(false);
        assert_eq!(receive(18, 0), 0);
        assert_ne!(receive(17, 0), 0);
        receive(17, Posted::WinCombo(Combo::Run).encode());
        receive(17, Posted::StartTap.encode());
        stop();
        assert_eq!(receive(17, 0), 0);
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), vec![Posted::StartTap]);
    }

    #[test]
    fn only_trial_actions_cross_the_boundary() {
        assert!(allowed(Posted::StartTap, WIN));
        assert!(!allowed(Posted::StartTap, ALT));
        assert!(allowed(Posted::WinCombo(Combo::Search), SEARCH));
        assert!(!allowed(Posted::WinCombo(Combo::Run), 15));
        assert!(!allowed(Posted::Chord { effect: Effect::Close, seq: 1 }, 15));
        assert!(allowed(Posted::Chord { effect: Effect::Choose, seq: 1 }, ALT));
    }
}
