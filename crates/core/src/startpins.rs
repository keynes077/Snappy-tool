//! What is pinned in the Start menu of Windows, as `Export-StartLayout` writes it.
use serde_json::Value;

/// `apps` are (id, name) of what is installed. A pin given as a shortcut is found by its name.
/// What is not installed is left out.
pub fn read(json: &str, apps: &[(String, String)]) -> Vec<String> {
    let Ok(v) = serde_json::from_str::<Value>(json.trim_start_matches('\u{feff}')) else { return vec![] };
    let mut out: Vec<String> = vec![];
    for pin in v.get("pinnedList").and_then(Value::as_array).into_iter().flatten() {
        let text = |k: &str| pin.get(k).and_then(Value::as_str);
        let found = if let Some(id) = text("packagedAppId").or_else(|| text("desktopAppId")) {
            apps.iter().find(|a| a.0.eq_ignore_ascii_case(id))
        } else if let Some(link) = text("desktopAppLink") {
            let name = link.rsplit(['\\', '/']).next().unwrap_or("");
            let name = name.strip_suffix(".lnk").unwrap_or(name);
            apps.iter().find(|a| a.1.eq_ignore_ascii_case(name))
        } else {
            None
        };
        if let Some((id, _)) = found {
            if !out.contains(id) {
                out.push(id.clone());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pins_keep_their_order_and_unknown_ones_are_left_out() {
        let apps = [("Microsoft.Paint!App", "Paint"), ("Chrome", "Google Chrome"), ("x.exe", "File Explorer")].map(|(a, b)| (a.to_string(), b.to_string()));
        let json = "\u{feff}{\"pinnedList\":[{\"desktopAppId\":\"chrome\"},{\"packagedAppId\":\"Gone!App\"},{\"desktopAppLink\":\"%APPDATA%\\\\Programs\\\\File Explorer.lnk\"},{\"packagedAppId\":\"Microsoft.Paint!App\"}]}";
        assert_eq!(read(json, &apps), ["Chrome", "x.exe", "Microsoft.Paint!App"]);
        assert!(read("nonsense", &apps).is_empty());
    }
}
