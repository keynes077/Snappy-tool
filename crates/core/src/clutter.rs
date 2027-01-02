//! What installers and Windows put in the app list that nobody looks for there.
//! Hidden from the "All" list only: search still finds it, and nothing is removed.

/// Parts of a name.
const WORDS: [&str; 10] =
    ["uninstall", "readme", "read me", "release notes", "documentation", "application verifier", "all info (", "app recovery", "user guide", "user's guide"];
/// Whole names: extras and system tools that come with Windows.
const NAMES: [&str; 22] = [
    "get help",
    "tips",
    "feedback hub",
    "clipchamp",
    "microsoft clipchamp",
    "news",
    "microsoft news",
    "solitaire & casual games",
    "microsoft 365 copilot",
    "mixed reality portal",
    "dev home",
    "family",
    "character map",
    "component services",
    "iscsi initiator",
    "odbc data sources (32-bit)",
    "odbc data sources (64-bit)",
    "recoverydrive",
    "recovery drive",
    "steps recorder",
    "system configuration",
    "windows memory diagnostic",
];

pub fn is(name: &str, target: &str) -> bool {
    let name = name.trim().to_lowercase();
    let target = target.to_lowercase();
    NAMES.contains(&name.as_str()) || WORDS.iter().any(|w| name.contains(w)) || target.contains("\\windows kits\\")
}

#[cfg(test)]
mod tests {
    use super::is;

    #[test]
    fn leftovers_are_hidden_and_programs_are_not() {
        for n in ["Application Verifier (X64)", "Uninstall Blender", "All info (-x)", "App Recovery", "Get Help"] {
            assert!(is(n, ""), "{n}");
        }
        assert!(is("Debugger", r"C:\Program Files (x86)\Windows Kits\10\x.exe"));
        for n in ["Blender 5.3", "Calculator", "Cheat Engine", "Settings", "Feedback Studio", "Armoury Crate"] {
            assert!(!is(n, ""), "{n}");
        }
    }
}
