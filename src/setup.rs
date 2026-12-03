//! Connect to Claude Code: put `claude-usage-bridge.exe` in
//! `~/.claude/settings.json` as the `statusLine` command, and take it out
//! again (Disconnect).
//!
//! - Before any change the file is copied, byte for byte, to
//!   `<app dir>\backup\settings.claude.<date>.json`. Backups are never
//!   deleted or overwritten.
//! - Only `statusLine` changes. The other keys keep their order and values
//!   (`serde_json` with `preserve_order`), written with 2-space indents like
//!   Claude Code's own file.
//! - A status line the user already had is handed to the caller before the
//!   file is written (stored in the app's `settings.json`): the bridge keeps
//!   running it, and Disconnect puts it back as it was.
//! - A file that is not valid JSON is never written.

use serde_json::{Map, Value};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// The bridge's file name, next to `claude-usage.exe`.
pub const BRIDGE_EXE: &str = "claude-usage-bridge.exe";
/// Claude Code's settings file, in its config folder.
pub const CLAUDE_SETTINGS: &str = "settings.json";
/// Folder of the backups, in the app folder.
pub const BACKUP_DIR: &str = "backup";

#[derive(Debug)]
pub enum Error {
    /// `claude-usage-bridge.exe` is not next to the widget.
    BridgeMissing(PathBuf),
    /// The settings file is not valid JSON, or not a JSON object.
    NotJson,
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BridgeMissing(_) => write!(f, "{BRIDGE_EXE} was not found next to the widget."),
            Error::NotJson => write!(f, "Claude Code's settings.json is not valid JSON. Nothing was changed."),
            Error::Io(e) => write!(f, "Could not update Claude Code's settings.json ({e})."),
        }
    }
}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error::Io(e)
    }
}

/// Claude Code's `settings.json`.
pub fn claude_settings_path() -> Option<PathBuf> {
    crate::claude_dir().map(|d| d.join(CLAUDE_SETTINGS))
}

/// `claude-usage-bridge.exe` next to `exe`.
pub fn bridge_next_to(exe: &Path) -> PathBuf {
    exe.with_file_name(BRIDGE_EXE)
}

/// The `statusLine.command` for the bridge: the full path with forward
/// slashes (backslashes are escapes in bash). Without quotes when the path
/// allows it: then it runs the same in cmd.exe, PowerShell and Git Bash
/// (tested 3 Dec 2026; a quoted path is only a string in PowerShell). A path
/// with other characters, such as spaces, is quoted: that runs in cmd.exe
/// and Git Bash.
pub fn bridge_command(bridge: &Path) -> String {
    let path = bridge.display().to_string().replace('\\', "/");
    let plain = path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '/' | '.' | '_' | '-'));
    if plain {
        path
    } else {
        format!("\"{path}\"")
    }
}

/// Whether a status line command runs our bridge (from any folder).
pub fn is_bridge_command(command: &str) -> bool {
    command
        .to_ascii_lowercase()
        .contains(&BRIDGE_EXE.to_ascii_lowercase())
}

/// The command of a `statusLine` value, if it has one.
pub fn command_of(status_line: &Value) -> Option<&str> {
    status_line.get("command")?.as_str()
}

fn is_ours(status_line: Option<&Value>) -> bool {
    status_line
        .and_then(command_of)
        .is_some_and(is_bridge_command)
}

/// What Connect found and did.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectPlan {
    /// The new file content.
    pub text: String,
    /// The `statusLine` that was there, unless it already was the bridge
    /// (then the stored one stays as it is).
    pub previous: Previous,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Previous {
    /// Already connected (maybe from another folder): keep what is stored.
    Keep,
    /// What to store: the user's status line, or `None` if there was none.
    Store(Option<Value>),
}

fn parse_object(text: &str) -> Result<Map<String, Value>, Error> {
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(m)) => Ok(m),
        _ => Err(Error::NotJson),
    }
}

fn to_text(map: Map<String, Value>, newline: bool) -> String {
    let mut text = serde_json::to_string_pretty(&Value::Object(map)).unwrap_or_default();
    if newline {
        text.push('\n');
    }
    text
}

/// Ends with a newline like the old text (a new file does).
fn ends_with_newline(old: Option<&str>) -> bool {
    old.map_or(true, |t| t.ends_with('\n') || t.trim().is_empty())
}

/// The file with the bridge as its status line. `old`: the file now
/// (`None`: no file). Other fields of an existing `statusLine` (such as
/// `padding`) stay.
pub fn plan_connect(old: Option<&str>, bridge: &Path) -> Result<ConnectPlan, Error> {
    let mut map = parse_object(old.unwrap_or(""))?;
    let current = map.get("statusLine").cloned();
    let previous = if is_ours(current.as_ref()) {
        Previous::Keep
    } else {
        Previous::Store(current.clone())
    };
    let mut line = match current {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    line.insert("type".into(), Value::String("command".into()));
    line.insert("command".into(), Value::String(bridge_command(bridge)));
    if !line.contains_key("padding") {
        line.insert("padding".into(), Value::from(0));
    }
    map.insert("statusLine".into(), Value::Object(line));
    Ok(ConnectPlan {
        text: to_text(map, ends_with_newline(old)),
        previous,
    })
}

/// The file with the bridge taken out: `previous` back in its place, or no
/// `statusLine` at all. `None`: the status line is not the bridge (the user
/// changed it since), so nothing is to be done.
pub fn plan_disconnect(old: &str, previous: Option<&Value>) -> Result<Option<String>, Error> {
    let mut map = parse_object(old)?;
    if !is_ours(map.get("statusLine")) {
        return Ok(None);
    }
    match previous {
        // In place, so the key order is as before Connect.
        Some(p) => {
            map.insert("statusLine".into(), p.clone());
        }
        None => {
            map.shift_remove("statusLine");
        }
    }
    Ok(Some(to_text(map, ends_with_newline(Some(old)))))
}

/// Whether Claude Code's status line runs the bridge.
pub fn is_connected(claude_settings: &Path) -> bool {
    std::fs::read_to_string(claude_settings)
        .ok()
        .and_then(|t| parse_object(&t).ok())
        .is_some_and(|m| is_ours(m.get("statusLine")))
}

/// Copies `file` to `<backup_dir>\settings.claude.<date>.json` (a new name if
/// that exists). `None` when there is no file to copy.
pub fn backup(file: &Path, backup_dir: &Path, now: chrono::DateTime<chrono::Local>) -> io::Result<Option<PathBuf>> {
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    std::fs::create_dir_all(backup_dir)?;
    let stamp = now.format("%Y%m%d-%H%M%S");
    for n in 1..1000 {
        let name = if n == 1 {
            format!("settings.claude.{stamp}.json")
        } else {
            format!("settings.claude.{stamp}-{n}.json")
        };
        let path = backup_dir.join(name);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path);
        match file {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(&bytes)?;
                f.sync_all()?;
                return Ok(Some(path));
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other("no free backup name"))
}

fn read_optional(path: &Path) -> io::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(t) => Ok(Some(t)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// What a change did.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    pub backup: Option<PathBuf>,
    /// The file was written (Disconnect: `false` when the status line was
    /// not the bridge).
    pub changed: bool,
}

/// Connect: backup, then `store_previous` (unless already connected), then
/// the new file, written atomically.
pub fn connect(
    claude_settings: &Path,
    backup_dir: &Path,
    bridge: &Path,
    now: chrono::DateTime<chrono::Local>,
    store_previous: impl FnOnce(Option<Value>) -> io::Result<()>,
) -> Result<Done, Error> {
    if !bridge.is_file() {
        return Err(Error::BridgeMissing(bridge.to_path_buf()));
    }
    let old = read_optional(claude_settings)?;
    let plan = plan_connect(old.as_deref(), bridge)?;
    let backup = backup(claude_settings, backup_dir, now)?;
    if let Previous::Store(p) = plan.previous {
        store_previous(p)?;
    }
    if let Some(dir) = claude_settings.parent() {
        std::fs::create_dir_all(dir)?;
    }
    crate::write_atomic(claude_settings, plan.text.as_bytes())?;
    Ok(Done {
        backup,
        changed: true,
    })
}

/// Disconnect: backup, then the file with `previous` back. Nothing happens
/// when the status line is not the bridge.
pub fn disconnect(
    claude_settings: &Path,
    backup_dir: &Path,
    previous: Option<&Value>,
    now: chrono::DateTime<chrono::Local>,
) -> Result<Done, Error> {
    let Some(old) = read_optional(claude_settings)? else {
        return Ok(Done {
            backup: None,
            changed: false,
        });
    };
    let Some(text) = plan_disconnect(&old, previous)? else {
        return Ok(Done {
            backup: None,
            changed: false,
        });
    };
    let backup = backup(claude_settings, backup_dir, now)?;
    crate::write_atomic(claude_settings, text.as_bytes())?;
    Ok(Done {
        backup,
        changed: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const BRIDGE: &str = r"C:\Users\me\AppData\Local\Programs\ClaudeUsage\claude-usage-bridge.exe";

    /// Like Claude Code's own file (2 spaces, newline at the end).
    const PLAIN: &str = "{\n  \"cleanupPeriodDays\": 3650,\n  \"model\": \"opus\",\n  \"enabledPlugins\": {\n    \"x@y\": true\n  },\n  \"theme\": \"dark-ansi\"\n}\n";
    const WITH_LINE: &str = "{\n  \"model\": \"opus\",\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"bash ~/.claude/line.sh\",\n    \"padding\": 2\n  },\n  \"theme\": \"dark-ansi\"\n}\n";

    fn bridge() -> PathBuf {
        PathBuf::from(BRIDGE)
    }

    fn now() -> chrono::DateTime<chrono::Local> {
        use chrono::TimeZone;
        chrono::Local.with_ymd_and_hms(2026, 12, 3, 14, 5, 9).unwrap()
    }

    #[test]
    fn command_uses_forward_slashes_and_quotes_only_when_needed() {
        assert_eq!(
            bridge_command(&bridge()),
            "C:/Users/me/AppData/Local/Programs/ClaudeUsage/claude-usage-bridge.exe"
        );
        assert_eq!(
            bridge_command(Path::new(r"C:\Users\Jane Doe\Apps\claude-usage-bridge.exe")),
            r#""C:/Users/Jane Doe/Apps/claude-usage-bridge.exe""#
        );
        assert_eq!(
            bridge_command(Path::new(r"C:\Tools (x86)\claude-usage-bridge.exe")),
            r#""C:/Tools (x86)/claude-usage-bridge.exe""#
        );
        assert!(is_bridge_command(&bridge_command(&bridge())));
        assert!(is_bridge_command(r#""D:\x\Claude-Usage-Bridge.EXE""#));
        assert!(!is_bridge_command("bash ~/.claude/line.sh"));
    }

    #[test]
    fn connect_adds_status_line_and_keeps_the_rest() {
        let plan = plan_connect(Some(PLAIN), &bridge()).unwrap();
        assert_eq!(plan.previous, Previous::Store(None));
        let expected = PLAIN.replace(
            "  \"theme\": \"dark-ansi\"\n",
            "  \"theme\": \"dark-ansi\",\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"C:/Users/me/AppData/Local/Programs/ClaudeUsage/claude-usage-bridge.exe\",\n    \"padding\": 0\n  }\n",
        );
        assert_eq!(plan.text, expected);
        // And back: byte for byte the same file.
        assert_eq!(plan_disconnect(&plan.text, None).unwrap().as_deref(), Some(PLAIN));
    }

    #[test]
    fn connect_keeps_the_old_line_for_chaining_and_disconnect() {
        let plan = plan_connect(Some(WITH_LINE), &bridge()).unwrap();
        let old = json!({"type":"command","command":"bash ~/.claude/line.sh","padding":2});
        assert_eq!(plan.previous, Previous::Store(Some(old.clone())));
        let v: Value = serde_json::from_str(&plan.text).unwrap();
        assert_eq!(v["statusLine"]["command"], bridge_command(&bridge()));
        // Its own padding stays; key order of the file is unchanged.
        assert_eq!(v["statusLine"]["padding"], 2);
        let keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        assert_eq!(keys, ["model", "statusLine", "theme"]);
        assert_eq!(
            plan_disconnect(&plan.text, Some(&old)).unwrap().as_deref(),
            Some(WITH_LINE)
        );
    }

    #[test]
    fn connecting_twice_keeps_the_stored_line() {
        let first = plan_connect(Some(WITH_LINE), &bridge()).unwrap();
        let moved = PathBuf::from(r"D:\Tools\claude-usage-bridge.exe");
        let second = plan_connect(Some(&first.text), &moved).unwrap();
        assert_eq!(second.previous, Previous::Keep);
        let v: Value = serde_json::from_str(&second.text).unwrap();
        assert_eq!(v["statusLine"]["command"], "D:/Tools/claude-usage-bridge.exe");
    }

    #[test]
    fn missing_or_empty_file() {
        let plan = plan_connect(None, &bridge()).unwrap();
        assert_eq!(plan.previous, Previous::Store(None));
        assert!(plan.text.starts_with("{\n  \"statusLine\": {"), "{}", plan.text);
        assert!(plan.text.ends_with("}\n"));
        assert!(plan_connect(Some(""), &bridge()).is_ok());
        // BOM is accepted.
        assert!(plan_connect(Some("\u{feff}{}"), &bridge()).is_ok());
    }

    #[test]
    fn broken_json_is_never_written() {
        assert!(matches!(plan_connect(Some("{\"model\": "), &bridge()), Err(Error::NotJson)));
        assert!(matches!(plan_connect(Some("[1,2]"), &bridge()), Err(Error::NotJson)));
        assert!(matches!(plan_disconnect("{oops", None), Err(Error::NotJson)));
    }

    #[test]
    fn disconnect_leaves_a_line_the_user_changed() {
        assert_eq!(plan_disconnect(WITH_LINE, None).unwrap(), None);
        assert_eq!(plan_disconnect(PLAIN, None).unwrap(), None);
    }

    #[test]
    fn files_backup_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("claude").join(CLAUDE_SETTINGS);
        let backups = dir.path().join("app").join(BACKUP_DIR);
        let bridge = dir.path().join(BRIDGE_EXE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, WITH_LINE).unwrap();

        // No bridge next to the widget: nothing happens.
        let r = connect(&file, &backups, &bridge, now(), |_| Ok(()));
        assert!(matches!(r, Err(Error::BridgeMissing(_))));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), WITH_LINE);
        assert!(!backups.exists());

        std::fs::write(&bridge, b"").unwrap();
        let mut stored = None;
        let done = connect(&file, &backups, &bridge, now(), |p| {
            stored = p;
            Ok(())
        })
        .unwrap();
        let b1 = done.backup.unwrap();
        assert_eq!(b1.file_name().unwrap(), "settings.claude.20261203-140509.json");
        assert_eq!(std::fs::read_to_string(&b1).unwrap(), WITH_LINE);
        assert!(is_connected(&file));
        assert_eq!(command_of(stored.as_ref().unwrap()), Some("bash ~/.claude/line.sh"));

        // A failing store of the old line stops before the file is written.
        let before = std::fs::read(&file).unwrap();
        let r = connect(&file, &backups, &bridge, now(), |_| Err(io::Error::other("x")));
        assert!(r.is_ok(), "already connected: nothing to store");
        assert_eq!(std::fs::read(&file).unwrap(), before);

        let done = disconnect(&file, &backups, stored.as_ref(), now()).unwrap();
        assert!(done.changed);
        // Same second: a second name, the first backup untouched.
        let b2 = done.backup.unwrap();
        assert_ne!(b1, b2);
        assert_eq!(std::fs::read_to_string(&b1).unwrap(), WITH_LINE);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), WITH_LINE);
        assert!(!is_connected(&file));

        // Again: not ours any more, nothing written, no backup.
        let done = disconnect(&file, &backups, stored.as_ref(), now()).unwrap();
        assert!(!done.changed);
        assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 3);
    }

    #[test]
    fn store_failure_leaves_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(CLAUDE_SETTINGS);
        let bridge = dir.path().join(BRIDGE_EXE);
        std::fs::write(&bridge, b"").unwrap();
        std::fs::write(&file, WITH_LINE).unwrap();
        let r = connect(&file, &dir.path().join("b"), &bridge, now(), |_| {
            Err(io::Error::other("disk full"))
        });
        assert!(matches!(r, Err(Error::Io(_))));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), WITH_LINE);
    }

    #[test]
    fn connect_creates_a_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new").join(CLAUDE_SETTINGS);
        let bridge = dir.path().join(BRIDGE_EXE);
        std::fs::write(&bridge, b"").unwrap();
        let done = connect(&file, &dir.path().join("b"), &bridge, now(), |p| {
            assert_eq!(p, None);
            Ok(())
        })
        .unwrap();
        assert_eq!(done.backup, None);
        assert!(is_connected(&file));
        // Disconnect leaves an empty object, not a deleted file.
        disconnect(&file, &dir.path().join("b"), None, now()).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}\n");
    }
}
