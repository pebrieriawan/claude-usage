//! Session (5 h) and weekly (7 d) limits, as stored in `limits.json` by the
//! status line bridge, `claude-usage-bridge.exe`.

use chrono::{DateTime, Local, TimeZone};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const FILE_NAME: &str = "limits.json";

/// One limit window, ready for the UI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    /// 0–100.
    pub used_pct: f32,
    pub resets_at: DateTime<Local>,
}

impl Window {
    /// The window has reset and no newer data has arrived ("Not started yet").
    pub fn is_expired(&self, now: DateTime<Local>) -> bool {
        now >= self.resets_at
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub five_hour: Option<Window>,
    pub seven_day: Option<Window>,
    /// When the bridge last received limit data from Claude Code.
    pub updated_at: DateTime<Local>,
}

/// On-disk form of one window. Times are Unix epoch seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowFile {
    pub used_percentage: f64,
    pub resets_at: i64,
}

/// On-disk form of `limits.json`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LimitsFile {
    pub five_hour: Option<WindowFile>,
    pub seven_day: Option<WindowFile>,
    pub updated_at: i64,
}

impl WindowFile {
    fn to_window(self) -> Option<Window> {
        Some(Window {
            used_pct: self.used_percentage.clamp(0.0, 100.0) as f32,
            resets_at: local(self.resets_at)?,
        })
    }
}

impl LimitsFile {
    pub fn to_limits(&self) -> Option<Limits> {
        Some(Limits {
            five_hour: self.five_hour.and_then(WindowFile::to_window),
            seven_day: self.seven_day.and_then(WindowFile::to_window),
            updated_at: local(self.updated_at)?,
        })
    }
}

fn local(epoch_secs: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(epoch_secs, 0).single()
}

/// Reads `limits.json`. Missing or broken file → `None`.
pub fn read_file(path: &Path) -> Option<LimitsFile> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Reads `limits.json` and converts it for the UI.
pub fn load(path: &Path) -> Option<Limits> {
    read_file(path)?.to_limits()
}
