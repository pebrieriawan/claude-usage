//! What the window shows, worked out from a `Snapshot`:
//! limit texts and colour levels, the warning line, the Models list, the
//! line chart geometry, and the Stats tab (heatmap and overview). Plain data,
//! so it can be tested without a window.

use crate::collector::limits::{Limits, Window};
use crate::colors::{Palette, ThemeColor};
use crate::format;
use crate::store::{DayPoint, ModelRow, Snapshot, Tokens, HEATMAP_DAYS, HEATMAP_WEEKS};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};

/// Colour level of a ring or bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Below 75 %: blue.
    Normal,
    /// 75–89 %: yellow.
    High,
    /// 90 % and up: red.
    Critical,
}

impl Level {
    pub fn of(pct: u32) -> Level {
        if pct >= 90 {
            Level::Critical
        } else if pct >= 75 {
            Level::High
        } else {
            Level::Normal
        }
    }
}

/// One limit (session or week) as shown in a ring or bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitView {
    /// Rounded percentage used, 0–100.
    pub pct: u32,
    /// Line under the title: "Resets in 4m", "Not started yet", ….
    pub sub: String,
}

impl LimitView {
    pub fn level(&self) -> Level {
        Level::of(self.pct)
    }
}

pub const WAITING: &str = "Waiting for Claude Code…";
pub const NOT_STARTED: &str = "Not started yet";

fn limit_view(w: Option<Window>, now: DateTime<Local>) -> LimitView {
    match w {
        Some(w) if !w.is_expired(now) => LimitView {
            pct: format::percent(w.used_pct),
            sub: format!(
                "Resets in {}",
                format::countdown((w.resets_at - now).num_seconds())
            ),
        },
        // Reset and no newer data yet, or the window is missing.
        _ => LimitView {
            pct: 0,
            sub: NOT_STARTED.into(),
        },
    }
}

/// (session, week). Without any limit data: "Waiting for Claude Code…".
pub fn limits(limits: Option<&Limits>, now: DateTime<Local>) -> (LimitView, LimitView) {
    match limits {
        Some(l) => (limit_view(l.five_hour, now), limit_view(l.seven_day, now)),
        None => {
            let waiting = LimitView {
                pct: 0,
                sub: WAITING.into(),
            };
            (waiting.clone(), waiting)
        }
    }
}

/// The one-line warning under Models.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    /// `High` (yellow) or `Critical` (red).
    pub level: Level,
    pub text: String,
}

/// `None` while both limits are below 75 %. Otherwise the limit with the
/// highest percentage speaks (weekly on a tie), or one combined message
/// when both are at 75 % or more.
pub fn alert(session: u32, week: u32) -> Option<Alert> {
    let level = Level::of(session.max(week));
    if level == Level::Normal {
        return None;
    }
    let critical = level == Level::Critical;
    let text = if session >= 75 && week >= 75 {
        if critical {
            "Session & weekly limits almost reached".to_string()
        } else {
            "Session & weekly usage are getting high".to_string()
        }
    } else {
        let (name, pct) = if week >= session {
            ("Weekly", week)
        } else {
            ("Session", session)
        };
        let what = if critical {
            "limit almost reached"
        } else {
            "usage is getting high"
        };
        format!("{name} {what} · {}% left", 100 - pct)
    };
    Some(Alert { level, text })
}

/// One row of the Models list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRowView {
    pub name: String,
    /// `58%`, `<0.1%`.
    pub share: String,
    /// `In 68.6K · Out 33.4M · Cache 7.3B / 96.8M`, or `Total 12.3K · details
    /// unavailable` for a model known only from stats-cache days.
    pub detail: String,
    pub color: ThemeColor,
}

/// Text used when tokens are known only as a total (days imported from
/// `stats-cache.json`).
pub const NO_DETAILS: &str = "details unavailable";

fn has_split(t: &Tokens) -> bool {
    t.input + t.output + t.cache_read + t.cache_write > 0
}

/// Detail line of a model row. Only the split part of the tokens is
/// listed; with no split at all, the total instead.
pub fn model_detail(t: &Tokens) -> String {
    if !has_split(t) && t.unsplit > 0 {
        return format!("Total {} · {NO_DETAILS}", format::compact(t.unsplit));
    }
    format!(
        "In {} · Out {} · Cache {} / {}",
        format::compact(t.input),
        format::compact(t.output),
        format::compact(t.cache_read),
        format::compact(t.cache_write),
    )
}

pub fn model_rows(models: &[ModelRow], palette: &Palette) -> Vec<ModelRowView> {
    models
        .iter()
        .map(|m| ModelRowView {
            name: m.name.clone(),
            share: format::share(m.share),
            detail: model_detail(&m.tokens),
            color: palette.get(&m.model),
        })
        .collect()
}

/// Chart box, in logical pixels (the Models card's inner width).
pub const CHART_WIDTH: f32 = 310.0;
pub const CHART_HEIGHT: f32 = 96.0;
/// Plot area: x from `PLOT_X` to `CHART_WIDTH`, y from `PLOT_TOP` (highest
/// value) down to `PLOT_BOTTOM` (zero). Left of it are the y labels.
pub const PLOT_X: f32 = 34.0;
pub const PLOT_TOP: f32 = 6.0;
pub const PLOT_BOTTOM: f32 = 90.0;

/// One line of the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartLine {
    /// Index into the snapshot's models (and the Models list).
    pub model: usize,
    /// SVG path commands in chart pixels.
    pub commands: String,
}

/// A date under the x axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    pub label: String,
    /// Centre of the label, chart pixels.
    pub x: f32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chart {
    /// Drawn in order: the biggest model last, on top.
    pub lines: Vec<ChartLine>,
    /// Filled area under the leading line (biggest or focused model).
    pub area: String,
    /// Model of `area`.
    pub area_model: usize,
    /// Y labels: top and middle (the bottom is always 0).
    pub y_max: String,
    pub y_mid: String,
    pub ticks: Vec<Tick>,
}

/// Line chart of tokens per day. `focus` is an index into the
/// models: only that line is drawn and the y axis fits it.
pub fn chart(daily: &[DayPoint], model_count: usize, focus: Option<usize>) -> Chart {
    let n = daily.len();
    if n == 0 || model_count == 0 {
        return Chart::default();
    }
    let shown: Vec<usize> = match focus {
        Some(i) if i < model_count => vec![i],
        _ => (0..model_count).rev().collect(),
    };
    let lead = *shown.last().unwrap_or(&0);
    let value = |d: &DayPoint, m: usize| d.tokens.get(m).copied().unwrap_or(0);
    let max = shown
        .iter()
        .flat_map(|&m| daily.iter().map(move |d| value(d, m)))
        .max()
        .unwrap_or(0);

    let plot_w = CHART_WIDTH - PLOT_X;
    let x = |i: usize| {
        if n == 1 {
            PLOT_X + plot_w * i as f32
        } else {
            PLOT_X + plot_w * i as f32 / (n - 1) as f32
        }
    };
    let y = |v: u64| {
        if max == 0 {
            PLOT_BOTTOM
        } else {
            PLOT_BOTTOM - (PLOT_BOTTOM - PLOT_TOP) * (v as f64 / max as f64) as f32
        }
    };
    let path = |m: usize| {
        let mut s = String::new();
        let mut point = |i: usize, v: u64| {
            let cmd = if s.is_empty() { 'M' } else { 'L' };
            s.push_str(&format!("{cmd}{:.1} {:.1} ", x(i), y(v)));
        };
        for (i, d) in daily.iter().enumerate() {
            point(i, value(d, m));
        }
        // A single day still gets a visible line across the plot.
        if n == 1 {
            point(1, value(&daily[0], m));
        }
        s.trim_end().to_string()
    };

    let lines: Vec<ChartLine> = shown
        .iter()
        .map(|&m| ChartLine {
            model: m,
            commands: path(m),
        })
        .collect();
    let right = if n == 1 { x(1) } else { x(n - 1) };
    let area = format!(
        "{} L{right:.1} {PLOT_BOTTOM:.1} L{PLOT_X:.1} {PLOT_BOTTOM:.1} Z",
        path(lead)
    );

    // Four dates at even steps, the last short of the right edge so its
    // label fits (as in the design).
    let mut ticks: Vec<Tick> = Vec::new();
    let mut last_index = None;
    for k in 0..4 {
        let i = ((k as f32 * 2.0 / 7.0) * (n - 1) as f32).round() as usize;
        if last_index == Some(i) {
            continue;
        }
        last_index = Some(i);
        ticks.push(Tick {
            label: format::short_date(daily[i].date),
            x: x(i).clamp(14.0, CHART_WIDTH - 18.0),
        });
    }

    Chart {
        lines,
        area,
        area_model: lead,
        y_max: if max == 0 {
            String::new()
        } else {
            format::compact(max)
        },
        y_mid: if max == 0 {
            String::new()
        } else {
            format::compact(max / 2)
        },
        ticks,
    }
}

/// Month name above the heatmap column that holds its first day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthLabel {
    pub label: String,
    /// Column (week), 0 = oldest.
    pub week: usize,
}

/// The Activity heatmap: one cell per day, column = week, row =
/// weekday (Sunday first).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeatmapView {
    /// Index `week * 7 + weekday`. Level 0–4, `None` for days after today
    /// (not drawn).
    pub cells: Vec<Option<u8>>,
    pub months: Vec<MonthLabel>,
}

/// `levels` and `start` as in `Snapshot::heatmap` / `heatmap_start`.
pub fn heatmap(levels: &[u8; HEATMAP_DAYS], start: NaiveDate, today: NaiveDate) -> HeatmapView {
    let cells = levels
        .iter()
        .enumerate()
        .map(|(i, &l)| (start + Duration::days(i as i64) <= today).then_some(l))
        .collect();
    // A month is named over the week of its 1st, if that day has come.
    let months = (0..HEATMAP_WEEKS)
        .filter_map(|week| {
            (0..7)
                .map(|d| start + Duration::days((week * 7 + d) as i64))
                .find(|date| date.day() == 1 && *date <= today)
                .map(|date| MonthLabel {
                    label: date.format("%b").to_string(),
                    week,
                })
        })
        .collect();
    HeatmapView { cells, months }
}

/// The Stats overview as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsView {
    /// `Opus 5.5`, or `–` without usage.
    pub favorite: String,
    pub total: String,
    pub sessions: String,
    /// `35`, shown before `span`.
    pub active_days: String,
    /// `/ 63`; empty without usage.
    pub span: String,
    pub most_active_day: String,
    pub longest_session: String,
    pub longest_streak: String,
    pub current_streak: String,
    /// `Input 68.6K · Output 33.4M` and `Cache read 7.3B · Cache write
    /// 97.2M`; one `Total 12.3K · details unavailable` line when the range
    /// holds totals only.
    pub tokens: Vec<String>,
}

const NONE: &str = "–";

pub fn stats(snapshot: &Snapshot) -> StatsView {
    let s = &snapshot.stats;
    let t = &s.tokens;
    let tokens = if !has_split(t) && t.unsplit > 0 {
        vec![format!(
            "Total {} · {NO_DETAILS}",
            format::compact(t.unsplit)
        )]
    } else {
        vec![
            format!(
                "Input {} · Output {}",
                format::compact(t.input),
                format::compact(t.output)
            ),
            format!(
                "Cache read {} · Cache write {}",
                format::compact(t.cache_read),
                format::compact(t.cache_write)
            ),
        ]
    };
    StatsView {
        favorite: s.favorite_model.clone().unwrap_or_else(|| NONE.into()),
        total: format::compact(t.total()),
        sessions: s.sessions.to_string(),
        active_days: s.active_days.to_string(),
        span: if s.span_days == 0 {
            String::new()
        } else {
            format!("/ {}", s.span_days)
        },
        most_active_day: s
            .most_active_day
            .map(|(d, _)| format::short_date(d))
            .unwrap_or_else(|| NONE.into()),
        longest_session: if s.sessions == 0 {
            NONE.into()
        } else {
            format::duration(s.longest_session_secs)
        },
        longest_streak: format::days(s.longest_streak),
        current_streak: format::days(s.current_streak),
        tokens,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, NaiveDate, TimeZone};

    fn now() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 3, 13, 48, 0).unwrap()
    }

    fn window(pct: f32, secs: i64) -> Option<Window> {
        Some(Window {
            used_pct: pct,
            resets_at: now() + Duration::seconds(secs),
        })
    }

    #[test]
    fn limit_texts() {
        let l = Limits {
            five_hour: window(10.4, 4 * 60),
            seven_day: window(97.6, 11 * 3600 + 44 * 60),
            updated_at: now(),
        };
        let (s, w) = limits(Some(&l), now());
        assert_eq!((s.pct, s.sub.as_str()), (10, "Resets in 4m"));
        assert_eq!((w.pct, w.sub.as_str()), (98, "Resets in 11h 44m"));
        assert_eq!((s.level(), w.level()), (Level::Normal, Level::Critical));

        // Session has reset, no new message yet.
        let l = Limits {
            five_hour: window(80.0, -5),
            seven_day: None,
            updated_at: now(),
        };
        let (s, w) = limits(Some(&l), now());
        assert_eq!((s.pct, s.sub.as_str()), (0, NOT_STARTED));
        assert_eq!((w.pct, w.sub.as_str()), (0, NOT_STARTED));

        let (s, w) = limits(None, now());
        assert_eq!((s.sub.as_str(), w.sub.as_str()), (WAITING, WAITING));
    }

    #[test]
    fn levels() {
        assert_eq!(Level::of(74), Level::Normal);
        assert_eq!(Level::of(75), Level::High);
        assert_eq!(Level::of(89), Level::High);
        assert_eq!(Level::of(90), Level::Critical);
    }

    #[test]
    fn alerts() {
        assert_eq!(alert(10, 45), None);
        assert_eq!(alert(74, 74), None);
        let a = alert(10, 98).unwrap();
        assert_eq!(
            (a.level, a.text.as_str()),
            (Level::Critical, "Weekly limit almost reached · 2% left")
        );
        let a = alert(10, 82).unwrap();
        assert_eq!(
            (a.level, a.text.as_str()),
            (Level::High, "Weekly usage is getting high · 18% left")
        );
        let a = alert(91, 40).unwrap();
        assert_eq!(a.text, "Session limit almost reached · 9% left");
        let a = alert(77, 40).unwrap();
        assert_eq!(a.text, "Session usage is getting high · 23% left");
        let a = alert(92, 98).unwrap();
        assert_eq!(
            (a.level, a.text.as_str()),
            (Level::Critical, "Session & weekly limits almost reached")
        );
        let a = alert(80, 76).unwrap();
        assert_eq!(
            (a.level, a.text.as_str()),
            (Level::High, "Session & weekly usage are getting high")
        );
        // One high, the other critical: combined, red.
        let a = alert(95, 80).unwrap();
        assert_eq!(
            (a.level, a.text.as_str()),
            (Level::Critical, "Session & weekly limits almost reached")
        );
    }

    fn points(values: &[[u64; 2]]) -> Vec<DayPoint> {
        let start = NaiveDate::from_ymd_opt(2026, 10, 1).unwrap();
        values
            .iter()
            .enumerate()
            .map(|(i, v)| DayPoint {
                date: start + Duration::days(i as i64),
                tokens: v.to_vec(),
            })
            .collect()
    }

    #[test]
    fn chart_scales_to_shown_lines() {
        let daily = points(&[
            [100, 10],
            [400, 20],
            [0, 40],
            [200, 0],
            [50, 5],
            [10, 1],
            [0, 0],
            [30, 3],
        ]);
        let c = chart(&daily, 2, None);
        // Smaller model first, biggest drawn last.
        assert_eq!(
            c.lines.iter().map(|l| l.model).collect::<Vec<_>>(),
            vec![1, 0]
        );
        assert_eq!(c.area_model, 0);
        assert_eq!((c.y_max.as_str(), c.y_mid.as_str()), ("400", "200"));
        assert!(c.lines[1]
            .commands
            .starts_with("M34.0 69.0 L73.4 6.0 L112.9 90.0"));
        assert!(c.area.ends_with("L310.0 90.0 L34.0 90.0 Z"));
        // 8 days: ticks at days 0, 2, 4, 6.
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Oct 1", "Oct 3", "Oct 5", "Oct 7"]);

        // Focus on the small model: the y axis fits it.
        let c = chart(&daily, 2, Some(1));
        assert_eq!(c.lines.len(), 1);
        assert_eq!((c.lines[0].model, c.area_model), (1, 1));
        assert_eq!(c.y_max, "40");
        assert!(c.lines[0].commands.contains("L112.9 6.0"));
    }

    #[test]
    fn chart_edge_cases() {
        assert_eq!(chart(&[], 2, None), Chart::default());
        let one = chart(&points(&[[5, 0]]), 1, None);
        assert_eq!(one.lines[0].commands, "M34.0 6.0 L310.0 6.0");
        assert_eq!(one.ticks.len(), 1);
        let zero = chart(&points(&[[0, 0], [0, 0]]), 2, None);
        assert_eq!(zero.y_max, "");
        assert!(zero.lines[0].commands.contains("90.0"));
    }

    #[test]
    fn model_details() {
        let split = Tokens {
            input: 68_600,
            output: 33_400_000,
            cache_read: 7_300_000_000,
            cache_write: 96_800_000,
            unsplit: 0,
        };
        assert_eq!(
            model_detail(&split),
            "In 68.6K · Out 33.4M · Cache 7.3B / 96.8M"
        );
        // Mixed: only the split part is listed.
        let mixed = Tokens {
            unsplit: 5_000_000,
            ..split
        };
        assert_eq!(model_detail(&mixed), model_detail(&split));
        let only = Tokens {
            unsplit: 12_300,
            ..Tokens::default()
        };
        assert_eq!(model_detail(&only), "Total 12.3K · details unavailable");
        assert_eq!(
            model_detail(&Tokens::default()),
            "In 0 · Out 0 · Cache 0 / 0"
        );
    }

    #[test]
    fn heatmap_months_and_future_days() {
        // As in the design: opened Wed Dec 2, 2026; first column Sun Aug 23.
        let start = NaiveDate::from_ymd_opt(2026, 8, 23).unwrap();
        let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let mut levels = [1u8; HEATMAP_DAYS];
        levels[0] = 0;
        let h = heatmap(&levels, start, today);
        let months: Vec<(&str, usize)> = h
            .months
            .iter()
            .map(|m| (m.label.as_str(), m.week))
            .collect();
        assert_eq!(months, [("Sep", 1), ("Oct", 5), ("Nov", 10), ("Dec", 14)]);
        assert_eq!(h.cells[0], Some(0));
        // Last column: Sun Nov 29 – Wed Dec 2 drawn, Thu – Sat not.
        assert_eq!(h.cells[14 * 7 + 3], Some(1));
        assert_eq!(h.cells[14 * 7 + 4], None);
        assert_eq!(h.cells.iter().filter(|c| c.is_none()).count(), 3);

        // Dec 1 not reached yet: no "Dec".
        let h = heatmap(
            &levels,
            start - Duration::days(7),
            today - Duration::days(7),
        );
        assert_eq!(h.months.last().map(|m| m.label.as_str()), Some("Nov"));
    }
}
