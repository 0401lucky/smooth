use serde::{Deserialize, Serialize};

/// A browser as one of its profiles, in the words of the windows of that profile.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// The browser.
    pub app: String,
    pub name: String,
    /// The file of its icon, if it has one.
    pub icon: String,
    /// The command line that opens a window of this profile.
    pub command: String,
}

impl Profile {
    fn local_path(path: &str) -> bool {
        let bytes = path.as_bytes();
        (4..=4096).contains(&bytes.len())
            && bytes[0].is_ascii_alphabetic()
            && &bytes[1..3] == br":\"
            && !path[3..].chars().any(|c| c.is_control() || r#":/"<>|?*"#.contains(c))
            && path[3..].split('\\').all(|part| !part.is_empty() && !part.ends_with(['.', ' ']))
    }

    /// Return the program and the one Chromium profile selector, never a document or a URL.
    /// No filesystem probe: importing a config must not touch a path mentioned by the file.
    fn parts(line: &str) -> Option<(&str, &str)> {
        if line.len() > 4352 || line.chars().any(char::is_control) {
            return None;
        }
        let line = line.trim_matches(' ');
        let (exe, args) = match line.strip_prefix('"') {
            Some(line) => {
                let (exe, rest) = line.split_once('"')?;
                (exe, rest.strip_prefix(' ')?)
            }
            None => line.split_once(' ')?,
        };
        let name = exe.rsplit('\\').next()?;
        if !Self::local_path(exe) || !["chrome.exe", "msedge.exe", "brave.exe", "vivaldi.exe", "chromium.exe"].iter().any(|n| name.eq_ignore_ascii_case(n)) {
            return None;
        }
        let args = args.trim_matches(' ');
        let unquote = |s: &str| s.starts_with('"') && s.ends_with('"') && s.len() >= 2;
        let outer = unquote(args);
        let switch = if outer { &args[1..args.len() - 1] } else { args };
        let value = switch.strip_prefix("--profile-directory=")?;
        let folder = if !outer && unquote(value) { &value[1..value.len() - 1] } else { value };
        if folder != "Default" {
            let n = folder.strip_prefix("Profile ")?;
            if !outer && !unquote(value) || n.is_empty() || n.len() > 5 || n.starts_with('0') || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
        }
        Some((exe, folder))
    }

    /// Use the actual installed browser path, not a generic command supplied by a window or file.
    pub fn canonical_command(expected: &str, line: &str) -> Option<String> {
        let (exe, folder) = Self::parts(line)?;
        (Self::local_path(expected) && exe.eq_ignore_ascii_case(expected)).then(|| format!(r#""{expected}" --profile-directory="{folder}""#))
    }

    /// Check the catalog again when a saved profile is used, notably after importing from another PC.
    pub fn start_for(&self, expected: &str) -> Option<(String, String)> {
        let (exe, folder) = Self::parts(&self.command)?;
        (Self::local_path(expected) && exe.eq_ignore_ascii_case(expected)).then(|| (expected.into(), format!(r#"--profile-directory="{folder}""#)))
    }

    pub(super) fn repair(&mut self, id: &str) -> bool {
        let stable = |n: &str| !n.is_empty() && n.len() <= 250 && n.chars().all(|c| c.is_alphanumeric() || ".!_ -".contains(c));
        if !stable(&self.app) || !stable(id) || !crate::tasks::is_profile(id, &self.app) || id.len() <= self.app.len() + 1 {
            return false;
        }
        let Some((exe, folder)) = Self::parts(&self.command) else { return false };
        if self.name.trim().is_empty() || self.name.chars().count() > 80 || !self.name.chars().all(|c| c.is_alphanumeric() || " -_().'’".contains(c)) {
            self.name = folder.to_owned();
        }
        let mut parts = self.icon.rsplit('\\');
        let good = Self::local_path(&self.icon)
            && parts.next().and_then(|f| f.rsplit_once('.')).is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("ico"))
            && parts.next().is_some_and(|dir| dir.eq_ignore_ascii_case(folder))
            && parts.next().is_some_and(|dir| dir.eq_ignore_ascii_case("User Data"));
        if !good {
            self.icon.clear();
        }
        self.command = format!(r#""{exe}" --profile-directory="{folder}""#);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_only_reopens_the_catalogued_browser_with_its_single_selector() {
        let expected = r"C:\Program Files\Browser\chrome.exe";
        for (raw, folder) in [
            (r#"--profile-directory=Default"#, "Default"),
            (r#"--profile-directory="Default""#, "Default"),
            (r#"--profile-directory="Profile 1""#, "Profile 1"),
            (r#""--profile-directory=Profile 99999""#, "Profile 99999"),
        ] {
            let line = format!(r#""{}" {raw}"#, expected.to_ascii_uppercase());
            let command = Profile::canonical_command(expected, &line).unwrap();
            assert_eq!(command, format!(r#""{expected}" --profile-directory="{folder}""#));
            let p = Profile { command, ..Default::default() };
            assert_eq!(p.start_for(expected), Some((expected.into(), format!(r#"--profile-directory="{folder}""#))));
            assert!(p.start_for(r"D:\Other\chrome.exe").is_none());
        }
        for args in [
            "",
            "--profile-directory=",
            "--profile-directory=Profile 1",
            "--profile-directory=Default --new-window",
            "--profile-directory=Default https://example.invalid",
            "--profile-directory=Default report.pdf",
            r#"--profile-directory="Profile 0""#,
            r#"--profile-directory="Profile 100000""#,
        ] {
            assert!(Profile::canonical_command(expected, &format!(r#""{expected}" {args}"#)).is_none(), "{args}");
        }
        for exe in [r"C:\Browser\editor.exe", r"relative\chrome.exe", r"\\server\share\chrome.exe", r"C:\Else\..\Browser\chrome.exe", r"C:\Browser\extra:part\chrome.exe"] {
            assert!(Profile::canonical_command(exe, &format!(r#""{exe}" --profile-directory=Default"#)).is_none(), "{exe}");
        }
    }
    #[test]
    fn importing_profile_pins_never_retains_urls_arguments_or_an_unrelated_icon_or_label() {
        use crate::config::Config;
        let mut c = Config::default();
        let base = Profile {
            app: "SyntheticChrome".into(),
            name: "Work".into(),
            icon: r"C:\Users\Example\Browser\User Data\Profile 1\Work.ico".into(),
            command: r#""D:\Browser\chrome.exe" --profile-directory="Profile 1""#.into(),
        };
        let bad = Profile { command: format!("{} {}", base.command, "https://example.invalid"), ..base.clone() };
        let mixed = Profile { name: "https://not-a-label.invalid".into(), icon: r"\\fileshare\example\icon.ico".into(), ..base.clone() };
        c.bar.pins = Some(["SyntheticChrome.Work", "SyntheticChrome.Other", "SyntheticChrome.Art", "DifferentProfile.A"].map(String::from).to_vec());
        for (id, p) in [("SyntheticChrome.Work", base.clone()), ("SyntheticChrome.Other", bad), ("SyntheticChrome.Art", mixed), ("DifferentProfile.A", base.clone())] {
            c.bar.profiles.insert(id.into(), p);
        }
        let raw = c.text().unwrap();
        for again in [Config::parse(&raw), Config::given(&raw).unwrap(), c.imported(&raw).unwrap()] {
            assert_eq!(again.bar.profiles.len(), 2);
            assert_eq!(again.bar.profiles["SyntheticChrome.Work"], base);
            assert_eq!((&*again.bar.profiles["SyntheticChrome.Art"].name, &*again.bar.profiles["SyntheticChrome.Art"].icon), ("Profile 1", ""));
            let saved = again.text().unwrap();
            for omitted in ["https://", "fileshare", "not-a-label"] {
                assert!(!saved.contains(omitted));
            }
        }
    }
}
