//! Launch at startup: the `ClaudeUsage` value under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. Per user, so no
//! admin rights are needed.
//!
//! The key can be changed with `CLAUDE_USAGE_RUN_KEY` (a path under HKCU),
//! so tests and `--selftest` use `HKCU\Software\ClaudeUsageSelftest` and
//! never touch the real Run key.

use std::io;
use std::path::Path;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

/// Windows' Run key, under HKCU.
pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const VALUE_NAME: &str = "ClaudeUsage";
/// Where tests write instead, under HKCU. Deleted after each test run.
pub const TEST_KEY: &str = r"Software\ClaudeUsageSelftest";
/// Environment variable naming another key than `RUN_KEY`.
pub const KEY_VAR: &str = "CLAUDE_USAGE_RUN_KEY";

/// One registry value that starts the widget at sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEntry {
    /// Path of the key under HKCU.
    pub key: String,
    pub value: String,
}

impl RunEntry {
    /// The real entry, or the key named by `CLAUDE_USAGE_RUN_KEY`.
    pub fn from_env() -> RunEntry {
        let key = std::env::var(KEY_VAR)
            .ok()
            .filter(|k| !k.trim().is_empty())
            .unwrap_or_else(|| RUN_KEY.to_string());
        RunEntry {
            key,
            value: VALUE_NAME.to_string(),
        }
    }

    /// Writes (`true`) or removes (`false`) the entry for `exe`.
    /// Writing again also updates the path after the exe was moved.
    pub fn set(&self, enabled: bool, exe: &Path) -> io::Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if enabled {
            let (key, _) = hkcu.create_subkey(&self.key)?;
            return key.set_value(&self.value, &command(exe));
        }
        let key = match hkcu.open_subkey_with_flags(&self.key, winreg::enums::KEY_SET_VALUE) {
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        match key.delete_value(&self.value) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }

    /// The command stored now, if any.
    pub fn current(&self) -> Option<String> {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(&self.key)
            .ok()?
            .get_value(&self.value)
            .ok()
    }
}

/// The command Windows runs at sign-in.
pub fn command(exe: &Path) -> String {
    format!("\"{}\" --minimized", exe.display())
}

/// Deletes `HKCU\<TEST_KEY>` and everything in it (test clean-up). Refuses
/// any other key.
pub fn delete_test_key(key: &str) -> io::Result<()> {
    if !key.eq_ignore_ascii_case(TEST_KEY) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "only the test key can be deleted",
        ));
    }
    match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(key) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

/// Whether `HKCU\<key>` exists.
pub fn key_exists(key: &str) -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(key).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_quotes_the_path() {
        assert_eq!(
            command(Path::new(r"C:\Program Files\Claude Usage\claude-usage.exe")),
            r#""C:\Program Files\Claude Usage\claude-usage.exe" --minimized"#
        );
    }

    #[test]
    fn default_key_is_windows_run() {
        if std::env::var_os(KEY_VAR).is_none() {
            let e = RunEntry::from_env();
            assert_eq!(e.key, RUN_KEY);
            assert_eq!(e.value, VALUE_NAME);
        }
    }

    #[test]
    fn only_the_test_key_can_be_deleted() {
        assert!(delete_test_key(RUN_KEY).is_err());
        assert!(delete_test_key(r"Software\Microsoft").is_err());
    }

    /// Writes, reads and removes a value under the test key only, then
    /// deletes its own sub-key (the real Run key is never opened).
    #[test]
    fn set_and_remove_under_the_test_key() {
        let key = format!(r"{TEST_KEY}\unit-{}", std::process::id());
        let entry = RunEntry {
            key: key.clone(),
            value: "ClaudeUsageTest".into(),
        };
        let exe = Path::new(r"C:\Test Folder\claude-usage.exe");
        assert_eq!(entry.current(), None);
        // Removing what is not there is fine.
        entry.set(false, exe).unwrap();
        entry.set(true, exe).unwrap();
        assert_eq!(entry.current(), Some(command(exe)));
        // Written again with a moved exe: the path follows.
        let moved = Path::new(r"D:\Apps\claude-usage.exe");
        entry.set(true, moved).unwrap();
        assert_eq!(entry.current(), Some(command(moved)));
        entry.set(false, moved).unwrap();
        assert_eq!(entry.current(), None);

        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        hkcu.delete_subkey(&key).unwrap();
        // The parent too, unless another test run still uses it.
        let _ = hkcu.delete_subkey(TEST_KEY);
        assert!(!key_exists(&key));
    }
}
