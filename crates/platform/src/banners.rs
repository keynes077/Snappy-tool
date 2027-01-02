//! The pop-ups of Windows, off while ours are shown. Notifications still arrive in the list of Windows,
//! which is where ours come from. What each app had before is written down first, and put back.
use crate::util::{data_dir, reg_delete, reg_keys, reg_set_u32, reg_u32};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const VALUE: &str = "ShowBanner";

fn note() -> std::path::PathBuf {
    data_dir().join("banners.txt")
}
/// A line is the app, a tab, and what it had: a number, or nothing.
fn read() -> Vec<(String, Option<u32>)> {
    let text = std::fs::read_to_string(note()).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once('\t')).map(|(a, v)| (a.to_string(), v.parse().ok())).collect()
}

/// Every app Windows knows as a sender, and those given here.
pub fn silence<'a>(senders: impl Iterator<Item = &'a str>) {
    let mut apps = reg_keys(HKEY_CURRENT_USER, LIST);
    apps.extend(senders.filter(|s| !s.is_empty()).map(String::from));
    apps.sort();
    apps.dedup();
    apps.retain(|a| reg_u32(HKEY_CURRENT_USER, &format!("{LIST}\\{a}"), VALUE) != Some(0));
    if apps.is_empty() {
        return;
    }
    let mut before = read();
    for a in &apps {
        if !before.iter().any(|b| &b.0 == a) {
            before.push((a.clone(), reg_u32(HKEY_CURRENT_USER, &format!("{LIST}\\{a}"), VALUE)));
        }
    }
    let text: String = before.iter().map(|(a, v)| format!("{a}\t{}\n", v.map_or(String::new(), |v| v.to_string()))).collect();
    // Without the note there is no way back, so nothing changes.
    if smooth_core::store::write_atomic(&note(), text.as_bytes()).is_err() {
        return;
    }
    for a in &apps {
        let _ = reg_set_u32(HKEY_CURRENT_USER, &format!("{LIST}\\{a}"), VALUE, 0);
    }
}

/// Safe to call at any time, from any process.
pub fn restore() {
    if !note().exists() {
        return;
    }
    for (a, v) in read() {
        let at = format!("{LIST}\\{a}");
        match v {
            Some(v) => {
                let _ = reg_set_u32(HKEY_CURRENT_USER, &at, VALUE, v);
            }
            None => reg_delete(HKEY_CURRENT_USER, &at, VALUE),
        }
    }
    let _ = std::fs::remove_file(note());
}
