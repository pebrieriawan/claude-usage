//! Daily token totals from Claude Code's own `~/.claude/stats-cache.json`,
//! the file behind `/stats`.
//!
//! Claude Code keeps it after it deletes old JSONL files, so it is used to
//! fill days that neither the JSONL nor `cache.json` know. Only
//! `dailyModelTokens` is read:
//!
//! ```json
//! {"dailyModelTokens":[{"date":"2026-11-25","tokensByModel":{"claude-opus-5-5":467231319}}]}
//! ```
//!
//! Each value is one model's total for one day, counted the way `/stats`
//! counts (checked to equal our JSONL totals per day, Dec 2026). There is no
//! input/output/cache split, no session and no message data, so those stay
//! JSONL-only. The file is not an official API: anything unexpected is
//! skipped, and a missing or broken file gives no days.

use crate::store::{Day, Days};
use chrono::NaiveDate;
use serde_json::Value;
use std::path::Path;

pub const FILE_NAME: &str = "stats-cache.json";

/// Reads `dailyModelTokens` from the file at `path`.
pub fn load(path: &Path) -> Days {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .map(|v| parse(&v))
        .unwrap_or_default()
}

/// Days found in a parsed `stats-cache.json`, as token totals without a split.
pub fn parse(root: &Value) -> Days {
    let mut days = Days::new();
    let Some(list) = root.get("dailyModelTokens").and_then(Value::as_array) else {
        return days;
    };
    for item in list {
        let Some(date) = item
            .get("date")
            .and_then(Value::as_str)
            .and_then(|s| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").ok())
        else {
            continue;
        };
        let Some(models) = item.get("tokensByModel").and_then(Value::as_object) else {
            continue;
        };
        for (model, n) in models {
            if model.is_empty() || model.starts_with('<') {
                continue;
            }
            let Some(n) = tokens(n).filter(|n| *n > 0) else {
                continue;
            };
            let day: &mut Day = days.entry(date).or_default();
            day.models.entry(model.clone()).or_default().unsplit += n;
        }
    }
    days
}

/// Whole token count from a number or numeric string; negative or other → `None`.
fn tokens(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64().or_else(|| {
            n.as_f64()
                .filter(|f| f.is_finite() && *f >= 0.0)
                .map(|f| f as u64)
        }),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}
