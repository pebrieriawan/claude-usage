//! Data layer of the Claude Usage widget.
//!
//! Everything here reads local files only: Claude Code's JSONL history and the
//! `limits.json` written by the status line bridge (`claude-usage-bridge.exe`).
//! No network, no credentials.

pub mod cache;
pub mod collector;
pub mod colors;
pub mod format;
pub mod notice;
pub mod settings;
pub mod setup;
pub mod startup;
pub mod statusline;
pub mod store;
pub mod view;
pub mod watcher;

use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Folder for the app's own files: `%LOCALAPPDATA%\ClaudeUsage`.
/// `CLAUDE_USAGE_DIR` overrides it (tests and manual checks).
pub fn app_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_USAGE_DIR") {
        return Some(PathBuf::from(dir));
    }
    dirs::data_local_dir().map(|d| d.join("ClaudeUsage"))
}

/// Claude Code's config folder: `%USERPROFILE%\.claude`, or
/// `$CLAUDE_CONFIG_DIR` when Claude Code is configured that way.
pub fn claude_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return Some(PathBuf::from(dir));
    }
    dirs::home_dir().map(|h| h.join(".claude"))
}

/// Claude Code's `.claude.json`: in the home folder, or in
/// `$CLAUDE_CONFIG_DIR`.
pub fn account_file() -> Option<PathBuf> {
    std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(dirs::home_dir)
        .map(|d| d.join(collector::plan::FILE_NAME))
}

/// Claude Code's history folder: `<claude_dir>\projects`.
pub fn projects_dir() -> Option<PathBuf> {
    claude_dir().map(|d| d.join("projects"))
}

/// Writes `bytes` to a temporary file next to `path`, then renames it over
/// `path`, so readers never see a half-written file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let mut tmp_name = file_name.to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);

    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    // The widget may have the target open for a moment; retry briefly.
    let mut result = std::fs::rename(&tmp, path);
    for _ in 0..3 {
        if result.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        result = std::fs::rename(&tmp, path);
    }
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}
