//! What the window shows, worked out from a `Snapshot`:
//! limit texts and colour levels, the warning line, the Models list, the
//! line chart geometry, and the Stats tab (heatmap and overview). Plain data,
//! so it can be tested without a window.

use crate::collector::limits::{Limits, Window};
use crate::colors::{Palette, ThemeColor};
use crate::format;
use crate::store::{DayPoint, DayTotal, ModelRow, Snapshot, Tokens, HEATMAP_DAYS, HEATMAP_WEEKS};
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
/// Under both limits after Skip or Disconnect, and the line under Models.
pub const NOT_CONNECTED: &str = "Not connected";
pub const LIMITS_NOT_CONNECTED: &str = "Limits not connected";

/// Footer text after "Last updated": the
/// time alone only for today, otherwise which day, so an old reading never
/// looks fresh. Days are local calendar days, not 24 hours.
pub fn updated_text(at: DateTime<Local>, now: DateTime<Local>) -> String {
    let (day, today) = (at.date_naive(), now.date_naive());
    let time = at.format("%-I:%M %p");
    match (today - day).num_days() {
        // Below 0: a clock set back; nothing better to say than the time.
        i64::MIN..=0 => time.to_string(),
        1 => format!("yesterday, {time}"),
        n @ 2..=6 => format!("{n} days ago, {time}"),
        _ if day.year() == today.year() => format!("{}, {time}", format::short_date(day)),
        _ => format!("{}, {}", format::short_date(day), day.year()),
    }
}

/// Milliseconds until `resets_at`, rounded up: a timer that wakes a few
/// microseconds early still sees time left, not 0.
fn ms_left(resets_at: DateTime<Local>, now: DateTime<Local>) -> i64 {
    let us = (resets_at - now)
        .num_microseconds()
        .unwrap_or(i64::MAX - 999);
    (us + 999).div_euclid(1000)
}

/// Whole seconds until `resets_at`, rounded up: the last second before a
/// reset still reads "1m", never "0m".
fn secs_left(resets_at: DateTime<Local>, now: DateTime<Local>) -> i64 {
    (ms_left(resets_at, now) + 999).div_euclid(1000)
}

fn limit_view(w: Option<Window>, now: DateTime<Local>) -> LimitView {
    match w {
        Some(w) if !w.is_expired(now) => LimitView {
            pct: format::percent(w.used_pct),
            sub: format!(
                "Resets in {}",
                format::countdown(secs_left(w.resets_at, now))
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

/// Time until a countdown text ("Resets in 12m") next changes, or `None`
/// when no limit is counting down. The text shows whole minutes rounded
/// up, so it changes exactly when the time left reaches a whole minute; a
/// window's last change is its reset ("Not started yet"). Waking only then
/// replaces a 1-second timer: one wake per minute at most.
pub fn next_countdown_change(limits: Option<&Limits>, now: DateTime<Local>) -> Option<Duration> {
    let l = limits?;
    [l.five_hour, l.seven_day]
        .into_iter()
        .flatten()
        .filter(|w| !w.is_expired(now))
        .map(|w| {
            let left = ms_left(w.resets_at, now).max(1);
            let mins = (left + 59_999) / 60_000;
            Duration::milliseconds(left - (mins - 1) * 60_000)
        })
        .min()
}

/// Limits that have just reset.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Resets {
    pub session: bool,
    pub week: bool,
}

impl Resets {
    pub fn any(self) -> bool {
        self.session || self.week
    }

    pub fn or(self, o: Resets) -> Resets {
        Resets {
            session: self.session || o.session,
            week: self.week || o.week,
        }
    }
}

/// Notices when a limit resets: a window that was counting down has
/// reached its `resets_at`. Seen by the countdown timer at that moment, or
/// with the next data when the computer was asleep. A window that is
/// already over when the widget starts is not a reset it saw.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResetTracker {
    session: Option<DateTime<Local>>,
    week: Option<DateTime<Local>>,
}

impl ResetTracker {
    pub fn new(limits: Option<&Limits>, now: DateTime<Local>) -> Self {
        let mut t = Self::default();
        t.update(limits, now);
        t
    }

    /// Takes the current limits; returns which windows have reset since
    /// the last call.
    pub fn update(&mut self, limits: Option<&Limits>, now: DateTime<Local>) -> Resets {
        let active = |w: Option<Window>| w.filter(|w| !w.is_expired(now)).map(|w| w.resets_at);
        let (session, week) = limits
            .map(|l| (active(l.five_hour), active(l.seven_day)))
            .unwrap_or_default();
        let ended = |prev: Option<DateTime<Local>>| prev.is_some_and(|t| now >= t);
        let resets = Resets {
            session: ended(self.session),
            week: ended(self.week),
        };
        self.session = session;
        self.week = week;
        resets
    }
}

/// How long the green "… has reset" line stays.
pub const RESET_INFO_SECS: i64 = 8;

/// Text of the green line after a reset.
pub fn reset_text(r: Resets) -> Option<&'static str> {
    match (r.session, r.week) {
        (true, true) => Some("Session & weekly limits have reset"),
        (true, false) => Some("Session limit has reset"),
        (false, true) => Some("Weekly limit has reset"),
        (false, false) => None,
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
    /// `58.0%`, `<0.01%`.
    pub share: String,
    /// `In 68.6K · Out 33.4M · Cache 7.3B / 96.8M`.
    pub detail: String,
    pub color: ThemeColor,
}

/// Detail line of a model row.
pub fn model_detail(t: &Tokens) -> String {
    format!(
        "In {} · Out {} · Cache {} / {}",
        format::compact(t.input),
        format::compact(t.output),
        format::compact(t.cache_read),
        format::compact(t.cache_write),
    )
}

/// All rows, focused or not: a focus never changes a colour.
pub fn model_rows(models: &[ModelRow], palette: &Palette) -> Vec<ModelRowView> {
    let shown: Vec<&str> = models.iter().map(|m| m.model.as_str()).collect();
    models
        .iter()
        .zip(palette.shades(&shown))
        .map(|(m, color)| ModelRowView {
            name: m.name.clone(),
            share: format::share(m.share),
            detail: model_detail(&m.tokens),
            color,
        })
        .collect()
}

/// Colour of the favorite model's dot: as in the Models list, or its family's
/// full colour if it is not listed there.
pub fn favorite_color(snapshot: &Snapshot, rows: &[ModelRowView], palette: &Palette) -> Option<ThemeColor> {
    let id = snapshot.stats.favorite_model.as_deref()?;
    let listed = snapshot.models.iter().position(|m| m.model == id);
    Some(
        listed
            .and_then(|i| rows.get(i))
            .map_or_else(|| palette.full(id), |r| r.color),
    )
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

/// One day of the chart, shown while the pointer is near it.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartDay {
    /// `Sun, Oct 11`.
    pub date: String,
    /// Where the day is, chart pixels.
    pub x: f32,
    /// Height (chart pixels) and tokens (`884M`) per line, as `Chart::lines`.
    pub points: Vec<(f32, String)>,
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
    /// Every day of the range, oldest first.
    pub days: Vec<ChartDay>,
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

    let days = daily
        .iter()
        .enumerate()
        .map(|(i, d)| ChartDay {
            date: format::day_date(d.date),
            x: x(i),
            points: shown
                .iter()
                .map(|&m| (y(value(d, m)), format::short(value(d, m))))
                .collect(),
        })
        .collect();

    Chart {
        lines,
        area,
        area_model: lead,
        y_max: if max == 0 {
            String::new()
        } else {
            format::short(max)
        },
        y_mid: if max == 0 {
            String::new()
        } else {
            format::short(max / 2)
        },
        ticks,
        days,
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

/// Card over a heatmap day while the pointer is on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayTip {
    /// `Wed, Oct 21`.
    pub date: String,
    /// `221M`; empty for a day without activity.
    pub tokens: String,
    /// `7`; empty (row not shown) when the number is not known.
    pub sessions: String,
}

pub fn day_tip(date: NaiveDate, day: DayTotal) -> DayTip {
    let idle = day == DayTotal::default();
    DayTip {
        date: format::day_date(date),
        tokens: if idle {
            String::new()
        } else {
            format::short(day.tokens)
        },
        sessions: if day.sessions == 0 {
            String::new()
        } else {
            day.sessions.to_string()
        },
    }
}

/// Ring of a limit that is not connected: 32 separate dashes, each 3.75° of
/// a 100 px circle, 8 px thick with flat ends, centred every 11.25° from the
/// top. SVG path commands for a filled shape in the ring's 112 px box.
pub fn dashed_ring() -> String {
    const DASHES: u32 = 32;
    const STEP: f64 = 360.0 / DASHES as f64;
    const ARC: f64 = STEP / 3.0;
    let point = |deg: f64, r: f64| {
        let a = deg.to_radians();
        format!("{:.4} {:.4}", 56.0 + r * a.cos(), 56.0 + r * a.sin())
    };
    (0..DASHES)
        .map(|i| {
            let mid = -90.0 + f64::from(i) * STEP;
            let (a, b) = (mid - ARC / 2.0, mid + ARC / 2.0);
            format!(
                "M{} L{} A54 54 0 0 1 {} L{} A46 46 0 0 0 {} Z ",
                point(a, 46.0),
                point(a, 54.0),
                point(b, 54.0),
                point(b, 46.0),
                point(a, 46.0),
            )
        })
        .collect()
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
    /// 97.2M`; no lines when the range holds totals only.
    pub tokens: Vec<String>,
}

const NONE: &str = "–";

pub fn stats(snapshot: &Snapshot) -> StatsView {
    let s = &snapshot.stats;
    let t = &s.tokens;
    let tokens = if t.unsplit > 0 && t.unsplit == t.total() {
        Vec::new()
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
        favorite: s
            .favorite_model
            .as_deref()
            .map_or_else(|| NONE.into(), format::model_name),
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
    fn updated_texts() {
        let at = |y, m, d, h, min| Local.with_ymd_and_hms(y, m, d, h, min, 0).unwrap();
        let text = |t| updated_text(t, now());
        // The design's examples (opened Dec 3 here).
        assert_eq!(text(at(2026, 12, 3, 13, 48)), "1:48 PM");
        assert_eq!(text(at(2026, 12, 2, 13, 48)), "yesterday, 1:48 PM");
        assert_eq!(text(at(2026, 12, 1, 13, 48)), "2 days ago, 1:48 PM");
        assert_eq!(text(at(2026, 11, 24, 13, 48)), "Nov 24, 1:48 PM");
        assert_eq!(text(at(2025, 11, 28, 13, 48)), "Nov 28, 2025");
        // Calendar days: minutes apart, but yesterday.
        let late = at(2026, 12, 2, 23, 59);
        assert_eq!(updated_text(late, at(2026, 12, 3, 0, 1)), "yesterday, 11:59 PM");
        // 6 days is still counted, 7 is a date.
        assert_eq!(text(at(2026, 11, 27, 0, 5)), "6 days ago, 12:05 AM");
        assert_eq!(text(at(2026, 11, 26, 23, 59)), "Nov 26, 11:59 PM");
        // Across New Year the last days keep their names.
        let jan = at(2027, 1, 1, 8, 0);
        assert_eq!(updated_text(at(2026, 12, 31, 9, 0), jan), "yesterday, 9:00 AM");
        assert_eq!(updated_text(at(2026, 12, 25, 9, 0), jan), "Dec 25, 2026");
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
    fn countdown_rounds_up_to_the_reset() {
        let ms = |ms: i64| Limits {
            five_hour: Some(Window {
                used_pct: 10.0,
                resets_at: now() + Duration::milliseconds(ms),
            }),
            seven_day: None,
            updated_at: now(),
        };
        let sub = |l: &Limits| limits(Some(l), now()).0.sub;
        assert_eq!(sub(&ms(61_000)), "Resets in 2m");
        assert_eq!(sub(&ms(60_001)), "Resets in 2m");
        assert_eq!(sub(&ms(60_000)), "Resets in 1m");
        // Last moments before the reset: never "0m".
        assert_eq!(sub(&ms(400)), "Resets in 1m");
        let us = |us: i64| Limits {
            five_hour: Some(Window {
                used_pct: 10.0,
                resets_at: now() + Duration::microseconds(us),
            }),
            seven_day: None,
            updated_at: now(),
        };
        // A timer that wakes 0.5 ms early: still "1m", and it wakes again
        // in 1 ms, not a minute later.
        assert_eq!(sub(&us(500)), "Resets in 1m");
        assert_eq!(
            next_countdown_change(Some(&us(500)), now()).map(|d| d.num_milliseconds()),
            Some(1)
        );
        assert_eq!(sub(&ms(0)), NOT_STARTED);
    }

    #[test]
    fn next_countdown_change_is_the_next_whole_minute() {
        let at = |s: i64, w: i64| Limits {
            five_hour: Some(Window {
                used_pct: 10.0,
                resets_at: now() + Duration::milliseconds(s),
            }),
            seven_day: Some(Window {
                used_pct: 10.0,
                resets_at: now() + Duration::milliseconds(w),
            }),
            updated_at: now(),
        };
        let next = |l: &Limits| next_countdown_change(Some(l), now()).map(|d| d.num_milliseconds());
        // 2m 1.5s left: "3m" until 2m 0s, then "2m".
        assert_eq!(next(&at(121_500, 7 * 86_400_000)), Some(1_500));
        // The sooner of the two windows.
        assert_eq!(next(&at(7_200_000, 3_000)), Some(3_000));
        // On a whole minute: the text just changed, next change in 60 s.
        assert_eq!(next(&at(120_000, 7_200_000)), Some(60_000));
        // Both over: nothing counts down.
        assert_eq!(next(&at(-1, 0)), None);
        assert_eq!(next_countdown_change(None, now()), None);

        // Waking at the given time changes the text.
        let l = at(121_500, 7 * 86_400_000);
        let wake = now() + Duration::milliseconds(1_500);
        assert_eq!(limits(Some(&l), now()).0.sub, "Resets in 3m");
        assert_eq!(limits(Some(&l), wake).0.sub, "Resets in 2m");
    }

    #[test]
    fn resets_are_seen_once() {
        let l = |s: i64, w: i64| Limits {
            five_hour: window(30.0, s),
            seven_day: window(45.0, w),
            updated_at: now(),
        };
        let later = |secs: i64| now() + Duration::seconds(secs);
        let none = Resets::default();
        let session = Resets {
            session: true,
            week: false,
        };

        // Already over at start: not a reset the widget saw.
        let mut t = ResetTracker::new(Some(&l(-10, 3600)), now());
        assert_eq!(t.update(Some(&l(-10, 3600)), later(5)), none);

        // Counting down, then the time is reached: once.
        let data = l(3, 3600);
        let mut t = ResetTracker::new(Some(&data), now());
        assert_eq!(t.update(Some(&data), later(2)), none);
        assert_eq!(t.update(Some(&data), later(3)), session);
        assert_eq!(t.update(Some(&data), later(4)), none);
        // New data with the next window: not a second reset.
        assert_eq!(t.update(Some(&l(5 * 3600, 3600)), later(10)), none);

        // Asleep through the reset, then new data with the next window.
        let mut t = ResetTracker::new(Some(&l(3, 3600)), now());
        assert_eq!(t.update(Some(&l(5 * 3600, 3600)), later(600)), session);

        // The week resets while the data stays the same; both at once.
        let mut t = ResetTracker::new(Some(&l(3, 3)), now());
        let both = t.update(Some(&l(3, 3)), later(3));
        assert_eq!(reset_text(both), Some("Session & weekly limits have reset"));
        assert_eq!(reset_text(session), Some("Session limit has reset"));
        assert_eq!(
            reset_text(Resets {
                session: false,
                week: true
            }),
            Some("Weekly limit has reset")
        );
        assert_eq!(reset_text(none), None);

        // The resets_at moves a little before the end: no reset.
        let mut t = ResetTracker::new(Some(&l(3600, 7200)), now());
        assert_eq!(t.update(Some(&l(3590, 7200)), later(1)), none);
        // Waiting for data: nothing.
        let mut t = ResetTracker::new(None, now());
        assert_eq!(t.update(None, later(10)), none);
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

        // Hovering a day: the values in the order of the lines.
        assert_eq!(c.days.len(), 8);
        assert_eq!((c.days[0].date.as_str(), c.days[0].x), ("Thu, Oct 1", 34.0));
        assert_eq!(c.days[7].x, 310.0);
        assert_eq!(
            c.days[1].points,
            [(90.0 - 84.0 * 0.05, "20".to_string()), (6.0, "400".to_string())]
        );

        // Focus on the small model: the y axis fits it.
        let c = chart(&daily, 2, Some(1));
        assert_eq!(c.days[2].points, [(6.0, "40".to_string())]);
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
        assert_eq!(
            model_detail(&Tokens::default()),
            "In 0 · Out 0 · Cache 0 / 0"
        );
    }

    #[test]
    fn day_tips() {
        let date = NaiveDate::from_ymd_opt(2026, 10, 21).unwrap();
        let tip = |tokens, sessions| {
            let t = day_tip(date, DayTotal { tokens, sessions });
            (t.date, t.tokens, t.sessions)
        };
        let want = |t: &str, s: &str| ("Wed, Oct 21".to_string(), t.to_string(), s.to_string());
        assert_eq!(tip(221_000_000, 7), want("221M", "7"));
        // Lines without tokens: still an active day.
        assert_eq!(tip(0, 2), want("0", "2"));
        // Sessions not known: no row.
        assert_eq!(tip(1_200_000_000, 0), want("1.2B", ""));
        assert_eq!(tip(0, 0).1, "");
    }

    #[test]
    fn dashes_divide_the_ring() {
        let ring = dashed_ring();
        let dashes: Vec<&str> = ring.split('Z').filter(|s| !s.trim().is_empty()).collect();
        assert_eq!(dashes.len(), 32);
        // First dash: from -91.875° to -88.125°, on the inner edge.
        assert!(dashes[0].starts_with("M54.4949 10.0246 L54.2332 2.0289 A54 54 0 0 1 57.7668 2.0289"));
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
