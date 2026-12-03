//! `claude-usage.exe --statusline`: the bridge Claude Code runs as its status
//! line command.
//!
//! Claude Code pipes a JSON object to stdin. Its `rate_limits.five_hour` and
//! `rate_limits.seven_day` (each `used_percentage` 0–100 and `resets_at` Unix
//! epoch seconds) are written to `limits.json` atomically, and a short status
//! text is printed. On any error the output is empty and the exit code is 0:
//! the status line must never break Claude Code.
//!
//! `rate_limits` only exists for Pro/Max/Ultra, only after the first response
//! of a session, and a window can disappear once it resets. So a missing
//! window keeps the last known value until its `resets_at` has passed.

use crate::collector::limits::{self, LimitsFile, WindowFile};
use serde_json::Value;
use std::io::{self, Read, Write};
use std::path::Path;

/// Entry point for `--statusline`. Always returns exit code 0.
pub fn run() -> i32 {
    let out = run_inner().unwrap_or_default();
    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(out.as_bytes());
    let _ = stdout.flush();
    0
}

fn run_inner() -> Option<String> {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input).ok()?;
    let dir = crate::app_dir()?;
    let path = dir.join(limits::FILE_NAME);
    let now = chrono::Utc::now().timestamp();
    let next = update_limits_file(&path, &input, now)?;
    Some(status_text(&next, now))
}

/// Merges the limits found in `input` into the file at `path` and writes it.
/// Returns the current limits (new or previous), or `None` if there are none.
pub fn update_limits_file(path: &Path, input: &str, now: i64) -> Option<LimitsFile> {
    let prev = limits::read_file(path);
    match merge(prev.as_ref(), input, now) {
        Some(next) => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let bytes = serde_json::to_vec_pretty(&next).ok()?;
            write_atomic(path, &bytes).ok()?;
            Some(next)
        }
        None => prev,
    }
}

/// Builds the new `limits.json` content from the status line JSON.
///
/// Returns `None` when the input carries no limit data at all (nothing to
/// write: the previous file stays as it is).
pub fn merge(prev: Option<&LimitsFile>, input: &str, now: i64) -> Option<LimitsFile> {
    let (five_hour, seven_day) = parse_rate_limits(input)?;
    if five_hour.is_none() && seven_day.is_none() {
        return None;
    }
    let keep = |old: Option<WindowFile>| old.filter(|w| w.resets_at > now);
    Some(LimitsFile {
        five_hour: five_hour.or_else(|| keep(prev.and_then(|p| p.five_hour))),
        seven_day: seven_day.or_else(|| keep(prev.and_then(|p| p.seven_day))),
        updated_at: now,
    })
}

/// Reads `rate_limits.five_hour` and `rate_limits.seven_day` from the status
/// line JSON. `None` when the JSON is broken or has no `rate_limits`.
pub fn parse_rate_limits(input: &str) -> Option<(Option<WindowFile>, Option<WindowFile>)> {
    // PowerShell pipes add a UTF-8 BOM, which serde_json rejects.
    let input = input.trim_start_matches('\u{feff}');
    let root: Value = serde_json::from_str(input).ok()?;
    let rl = root.get("rate_limits")?;
    Some((
        parse_window(rl.get("five_hour")),
        parse_window(rl.get("seven_day")),
    ))
}

fn parse_window(v: Option<&Value>) -> Option<WindowFile> {
    let v = v?;
    let pct = number(v.get("used_percentage")?)?;
    let resets_at = epoch_secs(v.get("resets_at")?)?;
    if !pct.is_finite() {
        return None;
    }
    Some(WindowFile {
        used_percentage: pct.clamp(0.0, 100.0),
        resets_at,
    })
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Unix seconds from a number (seconds, or milliseconds if very large) or an
/// RFC 3339 string.
fn epoch_secs(v: &Value) -> Option<i64> {
    if let Some(n) = number(v) {
        let secs = if n > 1e11 { n / 1000.0 } else { n };
        return Some(secs as i64);
    }
    let s = v.as_str()?;
    Some(
        chrono::DateTime::parse_from_rfc3339(s.trim())
            .ok()?
            .timestamp(),
    )
}

/// Short text shown in Claude Code's status line, e.g. `Session 12% · Week 40%`.
pub fn status_text(l: &LimitsFile, now: i64) -> String {
    let part = |label: &str, w: Option<WindowFile>| {
        w.filter(|w| w.resets_at > now)
            .map(|w| format!("{label} {}%", w.used_percentage.round() as i64))
    };
    [part("Session", l.five_hour), part("Week", l.seven_day)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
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

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_764_800_000;

    fn input(five: Option<(f64, i64)>, seven: Option<(f64, i64)>) -> String {
        let w = |x: Option<(f64, i64)>| match x {
            Some((p, r)) => format!(r#"{{"used_percentage":{p},"resets_at":{r}}}"#),
            None => "null".into(),
        };
        format!(
            r#"{{"model":{{"id":"claude-opus-5-5"}},"rate_limits":{{"five_hour":{},"seven_day":{}}}}}"#,
            w(five),
            w(seven)
        )
    }

    #[test]
    fn reads_both_windows() {
        let l = merge(
            None,
            &input(Some((12.4, NOW + 3600)), Some((40.0, NOW + 86400))),
            NOW,
        )
        .unwrap();
        assert_eq!(l.five_hour.unwrap().used_percentage, 12.4);
        assert_eq!(l.seven_day.unwrap().resets_at, NOW + 86400);
        assert_eq!(l.updated_at, NOW);
        assert_eq!(status_text(&l, NOW), "Session 12% · Week 40%");
    }

    #[test]
    fn no_rate_limits_writes_nothing() {
        assert!(merge(None, r#"{"model":{"id":"x"}}"#, NOW).is_none());
        assert!(merge(None, "not json", NOW).is_none());
        assert!(merge(None, "", NOW).is_none());
        assert!(merge(None, &input(None, None), NOW).is_none());
    }

    #[test]
    fn missing_window_keeps_previous_until_reset() {
        let prev = merge(
            None,
            &input(Some((50.0, NOW + 60)), Some((30.0, NOW + 1000))),
            NOW,
        )
        .unwrap();
        // Session window missing, still before its reset: keep it.
        let l = merge(
            Some(&prev),
            &input(None, Some((31.0, NOW + 1000))),
            NOW + 10,
        )
        .unwrap();
        assert_eq!(l.five_hour.unwrap().used_percentage, 50.0);
        assert_eq!(l.seven_day.unwrap().used_percentage, 31.0);
        // After the reset time it is dropped.
        let l = merge(
            Some(&prev),
            &input(None, Some((31.0, NOW + 1000))),
            NOW + 61,
        )
        .unwrap();
        assert!(l.five_hour.is_none());
        assert_eq!(status_text(&l, NOW + 61), "Week 31%");
    }

    #[test]
    fn tolerant_value_types() {
        let s = r#"{"rate_limits":{"five_hour":{"used_percentage":"7","resets_at":"2025-12-03T23:00:00Z"},"seven_day":{"used_percentage":150,"resets_at":1764800000000}}}"#;
        let (five, seven) = parse_rate_limits(s).unwrap();
        let five = five.unwrap();
        assert_eq!(five.used_percentage, 7.0);
        assert_eq!(five.resets_at, 1_764_802_800);
        let seven = seven.unwrap();
        assert_eq!(seven.used_percentage, 100.0);
        assert_eq!(seven.resets_at, NOW);
        // Leading BOM (PowerShell pipes) is accepted.
        let bom = format!("\u{feff}{}", input(Some((5.0, NOW + 60)), None));
        assert_eq!(
            parse_rate_limits(&bom).unwrap().0.unwrap().used_percentage,
            5.0
        );
        // Missing fields → that window is ignored.
        let s = r#"{"rate_limits":{"five_hour":{"used_percentage":5}}}"#;
        assert_eq!(parse_rate_limits(s), Some((None, None)));
    }
}
