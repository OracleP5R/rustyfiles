//! Extra keys are ordinary, unmodified Windows hotkeys in the non-elevated Dock.
use crate::dock::triggers::KeyStep;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, AssocQueryStringW};
use windows::core::{PWSTR, w};

pub const KEYS: &[(u32, &str)] = &[
    (0xb6, "Launch app 1"), (0xb7, "Launch app 2"), (0xb4, "Mail"), (0xb5, "Media player"),
    (0xac, "Browser home"), (0xaa, "Browser search"), (0xab, "Favorites"), (0xa6, "Browser back"),
    (0xa7, "Browser forward"), (0xa8, "Browser refresh"), (0xa9, "Browser stop"),
    (0xb0, "Next track"), (0xb1, "Previous track"), (0xb2, "Stop media"), (0xb3, "Play / pause"),
    (0xad, "Mute"), (0xae, "Volume down"), (0xaf, "Volume up"),
    (0x70, "F1"), (0x71, "F2"), (0x72, "F3"), (0x73, "F4"), (0x74, "F5"), (0x75, "F6"),
    (0x76, "F7"), (0x77, "F8"), (0x78, "F9"), (0x79, "F10"), (0x7a, "F11"),
    (0x13, "Pause"), (0x91, "Scroll Lock"), (0x5d, "Menu"), (0x2c, "Print Screen"),
    (0x60, "Numpad 0"), (0x61, "Numpad 1"), (0x62, "Numpad 2"), (0x63, "Numpad 3"),
    (0x64, "Numpad 4"), (0x65, "Numpad 5"), (0x66, "Numpad 6"), (0x67, "Numpad 7"),
    (0x68, "Numpad 8"), (0x69, "Numpad 9"), (0x6a, "Numpad *"), (0x6b, "Numpad +"),
    (0x6d, "Numpad -"), (0x6e, "Numpad decimal"), (0x6f, "Numpad /"),
    (0x7c, "F13"), (0x7d, "F14"), (0x7e, "F15"), (0x7f, "F16"), (0x80, "F17"), (0x81, "F18"),
    (0x82, "F19"), (0x83, "F20"), (0x84, "F21"), (0x85, "F22"), (0x86, "F23"), (0x87, "F24"),
];

pub fn browser() -> Option<std::path::PathBuf> {
    let mut buf = [0u16; 4096];
    let mut len = buf.len() as u32;
    unsafe { AssocQueryStringW(ASSOCF_IS_PROTOCOL, ASSOCSTR_EXECUTABLE, w!("https"), w!("open"), Some(PWSTR(buf.as_mut_ptr())), &mut len).ok().ok()?; }
    let path = std::path::PathBuf::from(String::from_utf16_lossy(&buf[..buf.iter().position(|&x| x == 0)?]));
    path.is_file().then_some(path)
}

/// Each comma-separated shortcut must contain a modifier. No recursive extra keys.
pub fn sequence(text: &str) -> Option<Vec<KeyStep>> {
    let mut steps = Vec::new();
    for (i, chord) in text.split(',').enumerate() {
        if i >= 8 { return None; }
        let (mods, key) = crate::hotkey::parse(&chord.trim().replace('+', "-"))?;
        if (0x7c..=0x87).contains(&key) || (0xa6..=0xb7).contains(&key) { return None; }
        let mut keys = Vec::new();
        for (flag, vk) in [(MOD_CONTROL, VK_CONTROL), (MOD_SHIFT, VK_SHIFT), (MOD_ALT, VK_MENU), (MOD_WIN, VK_LWIN)] {
            if mods.0 & flag.0 != 0 { keys.push(vk.0); }
        }
        keys.push(key as u16);
        steps.extend(keys.iter().map(|&vk| KeyStep { vk, up: false }));
        steps.extend(keys.into_iter().rev().map(|vk| KeyStep { vk, up: true }));
    }
    Some(steps)
}

#[test]
fn sequences_are_balanced_and_cannot_trigger_other_mappings() {
    let steps = sequence("Ctrl+Shift+T, Ctrl+L").unwrap();
    assert_eq!(steps.len(), 10);
    assert!(crate::dock::triggers::is_balanced(&steps));
    assert!(sequence("Ctrl+F13").is_none());
    assert!(sequence("Ctrl+C, bad").is_none());
}

/// Only inspect supported non-text keys while the settings window is in front.
pub fn detect(owner: isize) -> Option<usize> {
    if owner == 0 || crate::window::foreground() != owner { return None; }
    let down = |vk: u32| unsafe { GetAsyncKeyState(vk as i32) < 0 };
    let mut held: Vec<_> = KEYS.iter().map(|&(vk, _)| down(vk)).collect();
    let start = std::time::Instant::now();
    while owner != 0 && start.elapsed().as_secs() < 10 && crate::window::foreground() == owner && !down(0x1b) {
        for (i, &(vk, _)) in KEYS.iter().enumerate() {
            let pressed = down(vk);
            if pressed && !held[i] { return Some(i); }
            held[i] = pressed;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    None
}

#[test]
fn extra_key_codes_are_unique() {
    let mut seen = std::collections::HashSet::new();
    for &(vk, _) in KEYS { assert!(vk < 256 && seen.insert(vk)); }
    assert!(sequence("Alt+F4").is_some());
}
