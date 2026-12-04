//! Text formatting for numbers, shares, durations and model names.

use chrono::NaiveDate;

/// Token counts as K / M / B: `950`, `68.6K`, `33.4M`, `7.3B`, `660M`.
/// One decimal below 100 of a unit, none from 100 up.
pub fn compact(n: u64) -> String {
    const UNITS: [(f64, &str); 3] = [(1e3, "K"), (1e6, "M"), (1e9, "B")];
    if n < 1000 {
        return n.to_string();
    }
    let v = n as f64;
    let mut i = UNITS.iter().rposition(|(d, _)| v >= *d).unwrap_or(0);
    loop {
        let (div, unit) = UNITS[i];
        let x = v / div;
        let text = if x < 99.95 {
            format!("{x:.1}")
        } else {
            format!("{x:.0}")
        };
        // 999.96K rounds to "1000K": move up to the next unit instead.
        if text.parse::<f64>().unwrap_or(0.0) >= 1000.0 && i + 1 < UNITS.len() {
            i += 1;
            continue;
        }
        return format!("{text}{unit}");
    }
}

/// Shorter token counts for the chart's axis and the cards under the pointer:
/// `620K`, `87M`, `1.2B`, `2B`.
pub fn short(n: u64) -> String {
    let round = |unit: u64| (n + unit / 2) / unit;
    if n < 1000 {
        n.to_string()
    } else if round(1000) < 1000 {
        format!("{}K", round(1000))
    } else if round(1_000_000) < 1000 {
        format!("{}M", round(1_000_000))
    } else {
        let tenths = round(100_000_000);
        match tenths % 10 {
            0 => format!("{}B", tenths / 10),
            t => format!("{}.{t}B", tenths / 10),
        }
    }
}

/// A model's share of all tokens (`share` is 0–1), as the design
/// writes it: one decimal (`58.0%`), two from 99.5% up and
/// below 0.1% (`99.95%`, `0.03%`), then `<0.01%`. A model that is not alone
/// never reads as 100%.
pub fn share(share: f64) -> String {
    let pct = share * 100.0;
    if pct >= 100.0 {
        "100%".into()
    } else if pct >= 99.5 {
        // 99.996% would round to "100.00%".
        format!("{:.2}%", pct.min(99.99))
    } else if pct >= 0.1 {
        format!("{pct:.1}%")
    } else if pct >= 0.01 {
        format!("{pct:.2}%")
    } else {
        "<0.01%".into()
    }
}

/// Rounded limit percentage for the rings and bars.
pub fn percent(used_pct: f32) -> u32 {
    used_pct.clamp(0.0, 100.0).round() as u32
}

/// Countdown text after "Resets in": `4m`, `11h 44m`, `7d`, `6d 23h`.
/// Rounded up to whole minutes, so it never shows `0m` before the reset.
pub fn countdown(secs: i64) -> String {
    let mins = (secs.max(0) + 59) / 60;
    let (d, h, m) = (mins / 1440, mins / 60 % 24, mins % 60);
    match (d, h) {
        (0, 0) => format!("{m}m"),
        (0, _) => format!("{h}h {m}m"),
        (_, 0) => format!("{d}d"),
        _ => format!("{d}d {h}h"),
    }
}

/// Session length: `2d 18h 11m`, `3h 5m`, `12m`.
pub fn duration(secs: i64) -> String {
    let mins = secs.max(0) / 60;
    let (d, h, m) = (mins / 1440, mins / 60 % 24, mins % 60);
    if d > 0 {
        format!("{d}d {h}h {m}m")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

/// `1 day`, `5 days`.
pub fn days(n: u32) -> String {
    if n == 1 {
        "1 day".into()
    } else {
        format!("{n} days")
    }
}

/// `Oct 19`.
pub fn short_date(d: NaiveDate) -> String {
    d.format("%b %-d").to_string()
}

/// `Sun, Oct 11`.
pub fn day_date(d: NaiveDate) -> String {
    d.format("%a, %b %-d").to_string()
}

/// Model family and version parsed from a model id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelName {
    /// `Opus`, `Sonnet`, `Haiku`, `Fable`, …
    pub family: String,
    /// Version parts, e.g. `[5, 5]` for `claude-opus-5-5`. May be empty.
    pub version: Vec<u32>,
}

impl ModelName {
    /// `Opus 5.5`, `Sonnet 5`, `Haiku`.
    pub fn display(&self) -> String {
        if self.version.is_empty() {
            return self.family.clone();
        }
        let v: Vec<String> = self.version.iter().map(u32::to_string).collect();
        format!("{} {}", self.family, v.join("."))
    }
}

/// Parses ids such as `claude-opus-5-5`, `claude-sonnet-4-5-20250929`,
/// `claude-3-5-sonnet-20241022` or `claude-opus-4-6[1m]`.
/// Date suffixes (8 digits) are ignored. `None` if no family name is found.
pub fn parse_model(id: &str) -> Option<ModelName> {
    let id = id
        .split('[')
        .next()
        .unwrap_or(id)
        .trim()
        .to_ascii_lowercase();
    let id = id.strip_prefix("claude-").unwrap_or(&id);
    let mut family = None;
    let mut version = Vec::new();
    for part in id.split(['-', '.', '@']) {
        if part.is_empty() {
            continue;
        }
        if part.chars().all(|c| c.is_ascii_digit()) {
            if part.len() <= 2 {
                if let Ok(n) = part.parse() {
                    version.push(n);
                }
            }
        } else if family.is_none() && part.chars().all(|c| c.is_ascii_alphabetic()) {
            let mut c = part.chars();
            let first = c.next()?.to_ascii_uppercase();
            family = Some(format!("{first}{}", c.as_str()));
        }
    }
    Some(ModelName {
        family: family?,
        version,
    })
}

/// Model id without its date suffix: `claude-opus-5-6-20270115` →
/// `claude-opus-5-6`. Both name the same model, so they are counted together.
pub fn base_id(id: &str) -> &str {
    match id.rsplit_once('-') {
        Some((base, date)) if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) => base,
        _ => id,
    }
}

/// Display name for a model id: `claude-opus-5-5` → `Opus 5.5`.
/// Unknown formats are shown as-is.
pub fn model_name(id: &str) -> String {
    parse_model(id)
        .map(|m| m.display())
        .unwrap_or_else(|| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_numbers() {
        for (n, want) in [
            (0, "0"),
            (950, "950"),
            (620_000, "620K"),
            (999_600, "1M"),
            (60_500_000, "61M"),
            (884_000_000, "884M"),
            (999_700_000, "1B"),
            (1_160_000_000, "1.2B"),
            (2_000_000_000, "2B"),
        ] {
            assert_eq!(short(n), want);
        }
    }

    #[test]
    fn compact_numbers() {
        assert_eq!(compact(0), "0");
        assert_eq!(compact(950), "950");
        assert_eq!(compact(68_600), "68.6K");
        assert_eq!(compact(33_400_000), "33.4M");
        assert_eq!(compact(7_300_000_000), "7.3B");
        assert_eq!(compact(660_000_000), "660M");
        assert_eq!(compact(536_400_000), "536M");
        assert_eq!(compact(99_960), "100K");
        assert_eq!(compact(999_960), "1.0M");
        assert_eq!(compact(1_000), "1.0K");
    }

    #[test]
    fn shares() {
        // The design's own numbers.
        assert_eq!(share(0.9995), "99.95%");
        assert_eq!(share(0.0003), "0.03%");
        assert_eq!(share(0.58), "58.0%");
        assert_eq!(share(0.179), "17.9%");
        // Edges of each format.
        assert_eq!(share(1.0), "100%");
        assert_eq!(share(0.999_999), "99.99%");
        assert_eq!(share(0.9951), "99.51%");
        assert_eq!(share(0.994), "99.4%");
        assert_eq!(share(0.0011), "0.1%");
        assert_eq!(share(0.00011), "0.01%");
        assert_eq!(share(0.00009), "<0.01%");
    }

    #[test]
    fn countdowns_and_durations() {
        assert_eq!(countdown(4 * 60), "4m");
        assert_eq!(countdown(30), "1m");
        assert_eq!(countdown(11 * 3600 + 44 * 60), "11h 44m");
        assert_eq!(countdown(7 * 86400), "7d");
        assert_eq!(countdown(6 * 86400 + 23 * 3600 + 10), "6d 23h");
        assert_eq!(duration(2 * 86400 + 18 * 3600 + 11 * 60 + 5), "2d 18h 11m");
        assert_eq!(duration(3 * 3600 + 5 * 60), "3h 5m");
        assert_eq!(duration(59), "0m");
        assert_eq!(days(1), "1 day");
        assert_eq!(days(5), "5 days");
        assert_eq!(
            short_date(NaiveDate::from_ymd_opt(2026, 10, 19).unwrap()),
            "Oct 19"
        );
        assert_eq!(percent(89.5), 90);
    }

    #[test]
    fn model_names() {
        assert_eq!(model_name("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(model_name("claude-opus-5-6-20270115"), "Opus 5.6");
        assert_eq!(model_name("claude-nova-1"), "Nova 1");
        assert_eq!(model_name("claude-fable-5-2"), "Fable 5.2");
        assert_eq!(model_name("claude-sonnet-5"), "Sonnet 5");
        assert_eq!(model_name("claude-sonnet-4-5-20250929"), "Sonnet 4.5");
        assert_eq!(model_name("claude-opus-4-20250514"), "Opus 4");
        assert_eq!(model_name("claude-3-5-sonnet-20241022"), "Sonnet 3.5");
        assert_eq!(model_name("claude-opus-4-6[1m]"), "Opus 4.6");
        assert_eq!(model_name("claude-haiku-5-5"), "Haiku 5.5");
        assert_eq!(model_name("gpt-x"), "Gpt");
        assert_eq!(model_name("1234"), "1234");
        let m = parse_model("claude-opus-5-5").unwrap();
        assert_eq!((m.family.as_str(), m.version), ("Opus", vec![5, 5]));
    }
}
