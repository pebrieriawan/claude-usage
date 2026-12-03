//! Launch at startup: the `ClaudeUsage` value under
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. Per user, so no
//! admin rights are needed.

use std::io;
use std::path::Path;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "ClaudeUsage";

/// The command Windows runs at sign-in.
pub fn command(exe: &Path) -> String {
    format!("\"{}\" --minimized", exe.display())
}

/// Writes (`true`) or removes (`false`) the Run entry for `exe`.
/// Writing again also updates the path after the exe was moved.
pub fn set(enabled: bool, exe: &Path) -> io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu.create_subkey(RUN_KEY)?;
    if enabled {
        key.set_value(VALUE_NAME, &command(exe))
    } else {
        match key.delete_value(VALUE_NAME) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
}

/// The current Run entry, if any.
pub fn current() -> Option<String> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .ok()?
        .get_value(VALUE_NAME)
        .ok()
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
}
