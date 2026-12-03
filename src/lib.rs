//! Data layer of the Claude Usage widget.
//!
//! Everything here reads local files only: Claude Code's JSONL history and the
//! `limits.json` written by the `--statusline` bridge. No network, no credentials.

pub mod collector;
pub mod format;
pub mod statusline;
pub mod store;

use std::path::PathBuf;

/// Folder for the app's own files: `%LOCALAPPDATA%\ClaudeUsage`.
/// `CLAUDE_USAGE_DIR` overrides it (tests and manual checks).
pub fn app_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_USAGE_DIR") {
        return Some(PathBuf::from(dir));
    }
    dirs::data_local_dir().map(|d| d.join("ClaudeUsage"))
}

/// Claude Code's history folder: `%USERPROFILE%\.claude\projects`,
/// or `$CLAUDE_CONFIG_DIR\projects` when Claude Code is configured that way.
pub fn projects_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("CLAUDE_CONFIG_DIR") {
        return Some(PathBuf::from(dir).join("projects"));
    }
    dirs::home_dir().map(|h| h.join(".claude").join("projects"))
}
