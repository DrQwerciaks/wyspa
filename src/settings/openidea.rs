//! OpenIDEA's own `settings.toml`: scanned for the Settings window to show
//! whether it asks before running tools, and changed there only once the user
//! allows writing it. A backup of the old file stays beside it.

use std::path::PathBuf;

use super::edit::set_value;

/// The OpenIDEA settings file of this Windows account.
pub fn path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join(r"ai.l0ng.openidea\settings.toml"))
}

/// Why OpenIDEA's settings could not be read.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Problem {
    Missing,
    Unreadable,
}

/// What a scan of OpenIDEA's settings found.
#[derive(Clone, Debug, PartialEq)]
pub struct Scan {
    pub path: PathBuf,
    pub problem: Option<Problem>,
    /// `[mcpServer] runWithoutConfirmation`: tools run without asking.
    pub run_without_confirmation: Option<bool>,
    /// `[run] confirmRerun`: running a configuration again asks first.
    pub confirm_rerun: Option<bool>,
}

impl Scan {
    /// Whether OpenIDEA is set to run tools without asking.
    pub fn allowed(&self) -> bool {
        self.run_without_confirmation == Some(true)
    }

    /// Whether running a configuration again also skips its question.
    pub fn rerun_allowed(&self) -> bool {
        self.confirm_rerun == Some(false)
    }
}

/// Reads OpenIDEA's settings file now.
pub fn scan() -> Scan {
    let path = path().unwrap_or_default();
    match std::fs::read_to_string(&path) {
        Ok(text) => scan_text(path, &text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => missing(path, Problem::Missing),
        Err(_) => missing(path, Problem::Unreadable),
    }
}

fn missing(path: PathBuf, problem: Problem) -> Scan {
    Scan { path, problem: Some(problem), run_without_confirmation: None, confirm_rerun: None }
}

fn scan_text(path: PathBuf, text: &str) -> Scan {
    match text.parse::<toml::Table>() {
        Ok(table) => {
            let flag = |section: &str, key: &str| table.get(section).and_then(|s| s.get(key)).and_then(|v| v.as_bool());
            Scan {
                path,
                problem: None,
                run_without_confirmation: flag("mcpServer", "runWithoutConfirmation"),
                confirm_rerun: flag("run", "confirmRerun"),
            }
        }
        Err(_) => missing(path, Problem::Unreadable),
    }
}

/// `text` with OpenIDEA's confirmation keys set to allow running tools
/// without asking (`true`) or to ask again (`false`). Everything else in the
/// file stays as it was.
pub fn write_text(text: &str, allow: bool) -> String {
    let text = set_value(text, "mcpServer", "runWithoutConfirmation", if allow { "true" } else { "false" });
    set_value(&text, "run", "confirmRerun", if allow { "false" } else { "true" })
}

/// Changes OpenIDEA's settings file after the user allowed it. Only called
/// from the Settings window's confirmation dialog.
pub fn write(allow: bool) -> Result<Scan, String> {
    let path = path().ok_or_else(|| "APPDATA is not set".to_string())?;
    let old = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    // Refuse a file that is not TOML: writing now would lose every setting.
    let _: toml::Table = old.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let new = write_text(&old, allow);
    let _: toml::Table = new.parse().map_err(|e: toml::de::Error| e.to_string())?;
    let backup = path.with_extension("toml.wyspa-backup");
    std::fs::write(&backup, &old).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("toml.wyspa-tmp");
    std::fs::write(&tmp, &new).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| e.to_string())?;
    Ok(scan_text(path, &new))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_reads_the_two_confirmation_keys_and_their_absence_means_asking() {
        let s = scan_text(PathBuf::from("s.toml"), "[mcpServer]\nenabled = true\nrunWithoutConfirmation = true\n[run]\nconfirmRerun = false\n");
        assert_eq!(s.problem, None);
        assert!(s.allowed() && s.rerun_allowed());
        let s = scan_text(PathBuf::from("s.toml"), "[mcpServer]\nenabled = true\n");
        assert_eq!((s.problem, s.run_without_confirmation, s.confirm_rerun), (None, None, None));
        assert!(!s.allowed() && !s.rerun_allowed(), "no keys: OpenIDEA asks");
        let s = scan_text(PathBuf::from("s.toml"), "not = [toml");
        assert_eq!(s.problem, Some(Problem::Unreadable));
        assert!(!s.allowed() && !s.rerun_allowed());
    }

    #[test]
    fn allowing_writes_the_keys_and_keeps_the_rest_of_openideas_file() {
        let old = "# OpenIDEA\n[mcpServer]\nenabled = true\n\n[run]\nconfirmRerun = true\n\n[agents]\nx = 1\n";
        let on = write_text(old, true);
        let s = scan_text(PathBuf::from("s.toml"), &on);
        assert!(s.allowed() && s.rerun_allowed());
        assert!(on.contains("enabled = true") && on.contains("[agents]\nx = 1") && on.contains("# OpenIDEA"));
        let off = write_text(&on, false);
        let s = scan_text(PathBuf::from("s.toml"), &off);
        assert_eq!((s.run_without_confirmation, s.confirm_rerun), (Some(false), Some(true)));
        assert!(off.contains("enabled = true") && off.contains("[agents]\nx = 1"));
        // Tables OpenIDEA did not have yet are added where TOML wants them.
        let added = write_text("[mcpServer]\nenabled = true\n", true);
        let s = scan_text(PathBuf::from("s.toml"), &added);
        assert!(s.allowed() && s.rerun_allowed());
    }
}
