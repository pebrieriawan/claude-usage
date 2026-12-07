//! `settings.json`: the user's choices, kept between runs.
//!
//! ```json
//! {"theme":"light","view":"tank","tab":"usage","range":"all","stats_range":"all",
//!  "show_models":true,"always_on_top":true,"launch_at_startup":true,
//!  "size":"standard","playful":true,"locked":false,
//!  "window":{"x":1520,"y":20},"collapsed":false,"pill":{"x":1690,"y":8},"pill_left":false,
//!  "setup_done":true,
//!  "previous_status_line":{"type":"command","command":"…"}}
//! ```
//!
//! Missing fields take their defaults and unknown values fall back to them,
//! so an old or hand-edited file never stops the widget. Fields this version
//! does not know (written by a later one) are kept when saving.

use crate::store::Range;
use chrono::NaiveDate;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::io;
use std::path::Path;

pub const FILE_NAME: &str = "settings.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Light,
    Dark,
}

/// How the limits are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LimitView {
    /// "ring" in files of older versions.
    #[default]
    #[serde(alias = "ring")]
    Tank,
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabChoice {
    #[default]
    Usage,
    Stats,
}

/// Widget size: each has a layout of its own (`Metrics` in ui/theme.slint).
/// The pill and the Connect screen never change. The aliases are the names of
/// versions that only drew the panel bigger or smaller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WidgetSize {
    #[serde(alias = "small")]
    Compact,
    #[default]
    #[serde(alias = "medium")]
    Standard,
    #[serde(alias = "large")]
    Spacious,
}

impl WidgetSize {
    /// The highest panel of this size, logical pixels. Compact and Spacious:
    /// Stats, Last 30 days over six weeks (695 and 685 px).
    /// Standard: bar view with a banner (759 px).
    pub fn tallest(self) -> f32 {
        match self {
            WidgetSize::Compact => 700.0,
            WidgetSize::Standard => 760.0,
            WidgetSize::Spacious => 690.0,
        }
    }

    /// `Metrics.choice` in ui/theme.slint.
    pub fn index(self) -> i32 {
        match self {
            WidgetSize::Compact => 0,
            WidgetSize::Standard => 1,
            WidgetSize::Spacious => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WidgetSize::Compact => "Compact",
            WidgetSize::Standard => "Standard",
            WidgetSize::Spacious => "Spacious",
        }
    }
}

/// Top-left corner of the window, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    #[serde(deserialize_with = "or_default")]
    pub theme: ThemeMode,
    #[serde(deserialize_with = "or_default")]
    pub view: LimitView,
    #[serde(deserialize_with = "or_default")]
    pub tab: TabChoice,
    /// The Models card's range. Older versions had one range for
    /// both tabs, under this name.
    #[serde(serialize_with = "range_out", deserialize_with = "range_in")]
    pub range: Range,
    /// The Stats tab's range, kept on its own.
    #[serde(serialize_with = "range_out", deserialize_with = "range_in")]
    pub stats_range: Range,
    #[serde(deserialize_with = "or_true")]
    pub show_models: bool,
    #[serde(deserialize_with = "or_true")]
    pub always_on_top: bool,
    #[serde(deserialize_with = "or_true")]
    pub launch_at_startup: bool,
    #[serde(deserialize_with = "or_default")]
    pub size: WidgetSize,
    /// Playful messages in the banner (src/notice.rs).
    #[serde(deserialize_with = "or_true")]
    pub playful: bool,
    /// The panel and the pill cannot be dragged.
    #[serde(deserialize_with = "or_default")]
    pub locked: bool,
    /// The last night that had its late-night message.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Option::is_none")]
    pub late_night: Option<NaiveDate>,
    /// `None`: the top-right corner of the primary screen.
    #[serde(deserialize_with = "or_default")]
    pub window: Option<Position>,
    /// Collapsed to the pill.
    #[serde(deserialize_with = "or_default")]
    pub collapsed: bool,
    /// Top-left corner of the pill's window, in physical pixels. `None`:
    /// never collapsed so far (the tip how to do it still shows).
    #[serde(deserialize_with = "or_default")]
    pub pill: Option<Position>,
    /// The pill is at the left side of its window (it went to a left corner
    /// of the screen), so `pill` means another place for it.
    /// Missing in files of earlier versions: at the right side.
    #[serde(deserialize_with = "or_default")]
    pub pill_left: bool,
    /// The first-run setup (Connect or Skip) is over. Until then the
    /// widget opens on the Connect screen and leaves the Run entry alone.
    #[serde(deserialize_with = "or_default")]
    pub setup_done: bool,
    /// Claude Code's `statusLine` from before Connect, kept whole: the bridge
    /// still runs its command, and Disconnect puts it back.
    #[serde(deserialize_with = "or_default", skip_serializing_if = "Option::is_none")]
    pub previous_status_line: Option<serde_json::Value>,
    /// Fields of later phases or versions, written back unchanged.
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeMode::Light,
            view: LimitView::Tank,
            tab: TabChoice::Usage,
            range: Range::AllTime,
            stats_range: Range::AllTime,
            show_models: true,
            always_on_top: true,
            launch_at_startup: true,
            size: WidgetSize::Standard,
            playful: true,
            locked: false,
            late_night: None,
            window: None,
            collapsed: false,
            pill: None,
            pill_left: false,
            setup_done: false,
            previous_status_line: None,
            other: serde_json::Map::new(),
        }
    }
}

/// A value of the wrong type or an unknown name takes the default.
fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(
    d: D,
) -> Result<T, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(T::deserialize(v).unwrap_or_default())
}

fn or_true<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_bool().unwrap_or(true))
}

fn range_out<S: Serializer>(r: &Range, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(match r {
        Range::AllTime => "all",
        Range::Last30Days => "30d",
        Range::Last7Days => "7d",
    })
}

fn range_in<'de, D: Deserializer<'de>>(d: D) -> Result<Range, D::Error> {
    let v = serde_json::Value::deserialize(d)?;
    Ok(v.as_str().and_then(Range::from_arg).unwrap_or_default())
}

impl Settings {
    /// Reads `path`. `None` when the file does not exist (first run);
    /// a file that cannot be read or parsed gives the defaults.
    pub fn load(path: &Path) -> Option<Settings> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
            Err(_) => return Some(Settings::default()),
        };
        let mut s: Settings = serde_json::from_str(&text).unwrap_or_default();
        // Older versions kept the plan here; it comes from Claude Code now.
        s.other.remove("plan");
        Some(s)
    }

    /// Writes `path` atomically, creating its folder if needed.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        crate::write_atomic(path, &json)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_first_run() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(&dir.path().join(FILE_NAME)), None);
    }

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join(FILE_NAME);
        let s = Settings {
            theme: ThemeMode::Dark,
            view: LimitView::Bar,
            tab: TabChoice::Stats,
            range: Range::Last7Days,
            stats_range: Range::Last30Days,
            show_models: false,
            always_on_top: false,
            launch_at_startup: false,
            size: WidgetSize::Spacious,
            playful: false,
            locked: true,
            late_night: NaiveDate::from_ymd_opt(2026, 12, 4),
            window: Some(Position { x: -1200, y: 40 }),
            collapsed: true,
            pill: Some(Position { x: -1020, y: 28 }),
            pill_left: true,
            setup_done: true,
            previous_status_line: Some(serde_json::json!({"type":"command","command":"echo hi","padding":0})),
            other: serde_json::Map::new(),
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), Some(s));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"range\": \"7d\""), "{text}");
        assert!(text.contains("\"stats_range\": \"30d\""), "{text}");
        assert!(text.contains("\"view\": \"bar\""), "{text}");
    }

    #[test]
    fn bad_values_fall_back_and_unknown_fields_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(
            &path,
            r#"{"theme":"purple","view":3,"range":"90d","stats_range":7,"show_models":"no",
                "always_on_top":false,"window":{"x":"a"},"plan":"Pro plan",
                "collapsed":"yes","pill":"top right","pill_left":"yes","setup_done":"yes",
                "size":"huge","playful":1,"locked":"no","late_night":"today",
                "later_field":{"a":1}}"#,
        )
        .unwrap();
        let s = Settings::load(&path).unwrap();
        assert_eq!(s.theme, ThemeMode::Light);
        assert_eq!(s.view, LimitView::Tank);
        assert_eq!((s.range, s.stats_range), (Range::AllTime, Range::AllTime));
        assert!(s.show_models);
        assert!(!s.always_on_top);
        assert_eq!(s.window, None);
        assert!(!s.collapsed);
        assert_eq!(s.pill, None);
        assert!(!s.pill_left);
        assert!(!s.setup_done);
        assert_eq!((s.size, s.playful, s.locked), (WidgetSize::Standard, true, false));
        assert_eq!(s.late_night, None);
        assert_eq!(s.previous_status_line, None);
        assert_eq!(s.other.get("later_field"), Some(&serde_json::json!({"a":1})));

        s.save(&path).unwrap();
        let again = std::fs::read_to_string(&path).unwrap();
        assert!(again.contains("later_field"), "{again}");
        assert!(!again.contains("plan"), "{again}");
        assert!(!again.contains("previous_status_line"), "{again}");
    }

    /// Files of versions that had Small, Medium and Large, and rings.
    #[test]
    fn old_names() {
        for (name, size) in [
            ("small", WidgetSize::Compact),
            ("medium", WidgetSize::Standard),
            ("large", WidgetSize::Spacious),
            ("compact", WidgetSize::Compact),
            ("standard", WidgetSize::Standard),
            ("spacious", WidgetSize::Spacious),
        ] {
            let s: Settings = serde_json::from_value(serde_json::json!({ "size": name })).unwrap();
            assert_eq!(s.size, size, "{name}");
        }
        for (name, view) in [("ring", LimitView::Tank), ("tank", LimitView::Tank), ("bar", LimitView::Bar)] {
            let s: Settings = serde_json::from_value(serde_json::json!({ "view": name })).unwrap();
            assert_eq!(s.view, view, "{name}");
        }
        // One range for both tabs: it stays the Models card's; Stats starts at All time.
        let s: Settings = serde_json::from_value(serde_json::json!({ "range": "30d" })).unwrap();
        assert_eq!((s.range, s.stats_range), (Range::Last30Days, Range::AllTime));
        let json = serde_json::to_value(Settings { size: WidgetSize::Compact, ..Default::default() }).unwrap();
        assert_eq!(json["size"], "compact");
    }

    #[test]
    fn broken_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "{not json").unwrap();
        assert_eq!(Settings::load(&path), Some(Settings::default()));
    }

    #[test]
    fn empty_object_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(&path, "{}").unwrap();
        assert_eq!(Settings::load(&path), Some(Settings::default()));
    }
}
