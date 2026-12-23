//! Windows delivers banners before the listener sees a toast. Change the sender's
//! Windows preferences, and filter existing history without deleting it.
use windows_registry::{CURRENT_USER, Type};

const RULES: &str = r"Software\RustyFiles\NotificationRules";
const SENDERS: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode { Silent, Blocked }

fn valid(id: &str) -> bool {
    !id.trim().is_empty() && !id.contains(['\\', '\0']) && id.encode_utf16().count() <= 255
}

pub fn mode(id: &str) -> Option<Mode> {
    if !valid(id) { return None; }
    match CURRENT_USER.open(format!(r"{RULES}\{id}")).ok()?.get_u32("Mode").ok()? {
        1 => Some(Mode::Silent),
        2 => Some(Mode::Blocked),
        _ => None,
    }
}

pub fn list() -> Vec<(String, String, Mode)> {
    let Ok(root) = CURRENT_USER.open(RULES) else { return Vec::new() };
    let Ok(ids) = root.keys() else { return Vec::new() };
    let mut rows: Vec<_> = ids.filter_map(|id| {
        let m = mode(&id)?;
        let name = root.open(&id).ok()?.get_string("Name").ok().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| id.clone());
        Some((id, name, m))
    }).collect();
    rows.sort_by_cached_key(|r| r.1.to_lowercase());
    rows
}

fn fields(m: Mode) -> &'static [&'static str] {
    match m {
        Mode::Silent => &["ShowBanner", "SoundFile"],
        Mode::Blocked => &["Enabled"],
    }
}

pub fn reset(id: &str) -> Option<()> {
    let m = mode(id)?;
    let path = format!(r"{RULES}\{id}");
    let backup = CURRENT_USER.open(&path).ok()?;
    let sender = CURRENT_USER.create(format!(r"{SENDERS}\{id}")).ok()?;
    for &field in fields(m) {
        // Don't overwrite a subsequent explicit change in Windows Settings.
        let ours = if field == "SoundFile" {
            sender.get_value(field).is_ok_and(|v| v.ty() == Type::Other(0))
        } else { sender.get_u32(field).ok() == Some(0) };
        if !ours { continue; }
        if let Ok(value) = backup.get_value(field) {
            sender.set_value(field, &value).ok()?;
        } else {
            sender.remove_value(field).ok()?;
        }
    }
    CURRENT_USER.remove_tree(path).ok()
}

pub fn set(id: &str, name: &str, m: Mode) -> Option<()> {
    if !valid(id) { return None; }
    if mode(id).is_some() { reset(id)?; }
    let sender = CURRENT_USER.create(format!(r"{SENDERS}\{id}")).ok()?;
    let backup = CURRENT_USER.create(format!(r"{RULES}\{id}")).ok()?;
    backup.set_string("Name", name).ok()?;
    for &field in fields(m) {
        if let Ok(value) = sender.get_value(field) {
            backup.set_value(field, &value).ok()?;
        } else if backup.get_value(field).is_ok() {
            backup.remove_value(field).ok()?;
        }
    }
    backup.set_u32("Mode", if m == Mode::Silent { 1 } else { 2 }).ok()?;
    for &field in fields(m) {
        let result = if field == "SoundFile" {
            sender.set_bytes(field, Type::Other(0), &[]) // REG_NONE
        } else { sender.set_u32(field, 0) };
        if result.is_err() {
            let _ = reset(id);
            return None;
        }
    }
    Some(())
}

#[test]
fn sender_is_one_registry_component() {
    assert!(valid("Vendor.Package_123!App"));
    for id in ["", " ", "a\\b", "a\0b"] { assert!(!valid(id)); }
    assert!(!fields(Mode::Silent).contains(&"Enabled"));
}
