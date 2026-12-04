//! `settings.json`: the user's choices, kept between runs.
//!
//! ```json
//! {"theme":"light","view":"ring","tab":"usage","range":"all",
//!  "show_models":true,"always_on_top":true,"launch_at_startup":true,
//!  "size":"medium","playful":true,"locked":false,
//!  "window":{"x":1520,"y":20},"collapsed":false,"pill":{"x":1690,"y":8},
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
    #[default]
    Ring,
    Bar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabChoice {
    #[default]
    Usage,
    Stats,
}

/// Widget size: how big the panel is drawn (src/scale.rs). The pill never
/// changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WidgetSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl WidgetSize {
    pub fn factor(self) -> f32 {
        match self {
            WidgetSize::Small => 0.85,
            WidgetSize::Medium => 1.0,
            WidgetSize::Large => 1.15,
        }
    }

    /// The next one, for the menu.
    pub fn next(self) -> WidgetSize {
        match self {
            WidgetSize::Medium => WidgetSize::Large,
            WidgetSize::Large => WidgetSize::Small,
            WidgetSize::Small => WidgetSize::Medium,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            WidgetSize::Small => "Small",
            WidgetSize::Medium => "Medium",
            WidgetSize::Large => "Large",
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
    #[serde(serialize_with = "range_out", deserialize_with = "range_in")]
    pub range: Range,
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
            view: LimitView::Ring,
            tab: TabChoice::Usage,
            range: Range::AllTime,
            show_models: true,
            always_on_top: true,
            launch_at_startup: true,
            size: WidgetSize::Medium,
            playful: true,
            locked: false,
            late_night: None,
            window: None,
            collapsed: false,
            pill: None,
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
            show_models: false,
            always_on_top: false,
            launch_at_startup: false,
            size: WidgetSize::Large,
            playful: false,
            locked: true,
            late_night: NaiveDate::from_ymd_opt(2026, 12, 4),
            window: Some(Position { x: -1200, y: 40 }),
            collapsed: true,
            pill: Some(Position { x: -1020, y: 28 }),
            setup_done: true,
            previous_status_line: Some(serde_json::json!({"type":"command","command":"echo hi","padding":0})),
            other: serde_json::Map::new(),
        };
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), Some(s));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"range\": \"7d\""), "{text}");
        assert!(text.contains("\"view\": \"bar\""), "{text}");
    }

    #[test]
    fn bad_values_fall_back_and_unknown_fields_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        std::fs::write(
            &path,
            r#"{"theme":"purple","view":3,"range":"90d","show_models":"no",
                "always_on_top":false,"window":{"x":"a"},"plan":"Pro plan",
                "collapsed":"yes","pill":"top right","setup_done":"yes",
                "size":"huge","playful":1,"locked":"no","late_night":"today",
                "later_field":{"a":1}}"#,
        )
        .unwrap();
        let s = Settings::load(&path).unwrap();
        assert_eq!(s.theme, ThemeMode::Light);
        assert_eq!(s.view, LimitView::Ring);
        assert_eq!(s.range, Range::AllTime);
        assert!(s.show_models);
        assert!(!s.always_on_top);
        assert_eq!(s.window, None);
        assert!(!s.collapsed);
        assert_eq!(s.pill, None);
        assert!(!s.setup_done);
        assert_eq!((s.size, s.playful, s.locked), (WidgetSize::Medium, true, false));
        assert_eq!(s.late_night, None);
        assert_eq!(s.previous_status_line, None);
        assert_eq!(s.other.get("later_field"), Some(&serde_json::json!({"a":1})));

        s.save(&path).unwrap();
        let again = std::fs::read_to_string(&path).unwrap();
        assert!(again.contains("later_field"), "{again}");
        assert!(!again.contains("plan"), "{again}");
        assert!(!again.contains("previous_status_line"), "{again}");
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
