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

/// Owned by the dock's short-lived diagnostic session on its UI thread.
pub struct LauncherTrace {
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
            log::warn!("RFSTART observer={label} active={active}");
            if active { hooks.push(h); }
        }
        Self { hooks, windows: Vec::new(), start_tick }
    }

    /// Resolve the queued windows outside the callback. State is sampled at
    /// drain time, not necessarily at event time. Ignore recycled handles.
    pub fn report(&mut self, dock_start: Option<isize>) {
        let pending = PENDING.with(|cell| cell.take());
        if pending.dropped != 0 { log::warn!("RFSTART dropped={}", pending.dropped); }
        for (tick, kind, raw, pid) in pending.events {
            let hwnd = HWND(raw as *mut _);
            let mut now = 0;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut now)) };
            let ms = tick.wrapping_sub(self.start_tick);
            if pid == 0 || pid != now {
                if kind == EVENT_SYSTEM_FOREGROUND { log::warn!("RFSTART ms={ms} event=foreground host=gone"); }
                continue;
            }
            let host = if dock_start == Some(raw) {
                "dock-start"
            } else {
                crate::tasklist::exe_of(pid).as_deref().and_then(|p| p.file_name()).and_then(|s| s.to_str()).map(category).unwrap_or("unknown")
            };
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
                log::warn!("RFSTART ms={ms} event={action} host={host}");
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
            let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
            let focused = crate::window::foreground() == raw;
            let (width, height) = crate::window::rect_of(raw).map(|[l,t,r,b]| (r.saturating_sub(l), b.saturating_sub(t))).unwrap_or_default();
            log::warn!("RFSTART ms={ms} event={action} host={host} surface={token} class={class} size={width}x{height} visible_now={visible} focused_now={focused}");
        }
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
    #[test]
    fn only_known_names_and_classes_get_labels() {
        assert_eq!(super::category("SEARCHHOST.EXE"), "search");
        assert_eq!(super::category("StartMenuExperienceHost.exe"), "start");
        assert_eq!(super::category("NotSearchHost.exe"), "other");
        assert_eq!(super::class_group("Windows.UI.Core.CoreWindow"), "core");
        assert_eq!(super::class_group("Private class"), "other");
    }
}
