//! What the window shows, worked out from a `Snapshot`:
//! limit texts and colour levels, the Models list, the
//! line chart geometry, and the Stats tab (heatmap and overview). Plain data,
//! so it can be tested without a window.

use crate::collector::limits::{Limits, Window};
use crate::colors::{Palette, ThemeColor};
use crate::format;
use crate::settings::WidgetSize;
use crate::store::{DayPoint, DayTotal, ModelRow, Range, Snapshot, Tokens, HEATMAP_DAYS, HEATMAP_WEEKS};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};

/// Colour level of a tank or bar.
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

/// One limit (session or week) as shown in a tank or bar.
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

/// Part of a limit's `period` that is over, 0–1; `None` before it has begun.
pub fn elapsed(w: Option<Window>, period: Duration, now: DateTime<Local>) -> Option<f32> {
    let left = w.filter(|w| !w.is_expired(now))?.resets_at - now;
    let over = 1.0 - left.num_milliseconds() as f32 / period.num_milliseconds() as f32;
    Some(over.clamp(0.0, 1.0))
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

/// Plot area of the chart, in logical pixels: x from `PLOT_X` to its width, y
/// from `PLOT_MARGIN` (highest value) down to as much above its bottom (zero).
/// Left of it are the y labels.
pub const PLOT_X: f32 = 34.0;
pub const PLOT_MARGIN: f32 = 6.0;
/// The least height of a value above 0 on the chart.
pub const MIN_HEIGHT: f32 = 6.0;

/// SVG path commands of a monotone cubic curve through `points`, ordered by
/// x (Fritsch–Carlson):
/// it passes through every point, and between two points it stays between
/// their heights, so it never dips below 0 or overshoots a peak.
pub fn monotone(points: &[(f32, f32)]) -> String {
    let Some(&(x0, y0)) = points.first() else {
        return String::new();
    };
    let mut out = format!("M{x0:.1} {y0:.1}");
    let k = points.len();
    if k < 2 {
        return out;
    }
    let dx: Vec<f32> = points.windows(2).map(|w| w[1].0 - w[0].0).collect();
    let slope: Vec<f32> = points
        .windows(2)
        .zip(&dx)
        .map(|(w, dx)| (w[1].1 - w[0].1) / dx)
        .collect();
    let tangent: Vec<f32> = (0..k)
        .map(|i| {
            if i == 0 {
                slope[0]
            } else if i == k - 1 {
                slope[k - 2]
            } else {
                let (m0, m1, h0, h1) = (slope[i - 1], slope[i], dx[i - 1], dx[i]);
                if m0 * m1 <= 0.0 {
                    0.0
                } else {
                    3.0 * (h0 + h1) / ((2.0 * h1 + h0) / m0 + (h1 + 2.0 * h0) / m1)
                }
            }
        })
        .collect();
    for i in 0..k - 1 {
        let ((xa, ya), (xb, yb)) = (points[i], points[i + 1]);
        let h = dx[i] / 3.0;
        out.push_str(&format!(
            " C{:.1} {:.1} {:.1} {:.1} {xb:.1} {yb:.1}",
            xa + h,
            ya + tangent[i] * h,
            xb - h,
            yb - tangent[i + 1] * h
        ));
    }
    out
}

/// Width and height of the chart. Compact has none.
pub fn chart_size(size: WidgetSize, bar_view: bool, models: usize) -> (f32, f32) {
    match (size, bar_view) {
        // As wide as the panel.
        (WidgetSize::Spacious, true) => (430.0, 120.0),
        // Fills the card beside the limits.
        (WidgetSize::Spacious, false) => (270.0, (318.0 - 46.0 * models as f32).max(96.0)),
        // Standard; Compact has none.
        _ => (280.0, 96.0),
    }
}

/// One line of the chart.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartLine {
    /// Index into the snapshot's models (and the Models list).
    pub model: usize,
    /// SVG path commands in chart pixels.
    pub commands: String,
}

/// How much time one point of the chart covers:
/// picked from the length of the range, so the chart never has
/// more than about 90 points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Unit {
    #[default]
    Day,
    /// Seven days, counted back from today.
    Week,
    /// A calendar month.
    Month,
    /// A calendar quarter.
    Quarter,
}

impl Unit {
    /// For a range of `days` days. Last 30 days and Last 7 days are always
    /// per day; All time: up to 90 days per day, up to a year per week, up
    /// to five years per month, then per quarter.
    pub fn of(range: Range, days: usize) -> Unit {
        if range != Range::AllTime || days <= 90 {
            Unit::Day
        } else if days <= 366 {
            Unit::Week
        } else if days <= 1830 {
            Unit::Month
        } else {
            Unit::Quarter
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Unit::Day => "day",
            Unit::Week => "week",
            Unit::Month => "month",
            Unit::Quarter => "quarter",
        }
    }
}

/// The days behind one point of the chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bucket {
    pub first: NaiveDate,
    pub last: NaiveDate,
    /// Index of `first` and `last` in the range's days.
    pub from: usize,
    pub to: usize,
}

/// The `n` days from `first` in points of `unit`, oldest first. Weeks are
/// counted back from the last day (today), so the oldest one may be
/// shorter; months and quarters are calendar ones, the first and the last
/// cut by the range.
pub fn buckets(first: NaiveDate, n: usize, unit: Unit) -> Vec<Bucket> {
    let date = |i: usize| first + Duration::days(i as i64);
    let bucket = |from: usize, to: usize| Bucket {
        first: date(from),
        last: date(to),
        from,
        to,
    };
    let mut out = Vec::new();
    match unit {
        Unit::Day => out.extend((0..n).map(|i| bucket(i, i))),
        Unit::Week => {
            let mut to = n as i64 - 1;
            while to >= 0 {
                let from = (to - 6).max(0);
                out.push(bucket(from as usize, to as usize));
                to -= 7;
            }
            out.reverse();
        }
        Unit::Month | Unit::Quarter => {
            let span = if unit == Unit::Month { 1 } else { 3 };
            let mut from = 0;
            while from < n {
                let d = date(from);
                let month0 = d.month0() - d.month0() % span + span;
                let next = NaiveDate::from_ymd_opt(d.year() + (month0 / 12) as i32, month0 % 12 + 1, 1)
                    .unwrap_or(d);
                let to = (((next - first).num_days() - 1).max(from as i64) as usize).min(n - 1);
                out.push(bucket(from, to));
                from = to + 1;
            }
        }
    }
    out
}

/// What the card under the pointer says for a point: `Wed, Nov 12`,
/// `Nov 3 – 9`, `Oct 27 – Nov 2`, `Nov 2025`, `Q4 2025`. The newest month or
/// quarter is not over yet: ` · so far`.
pub fn bucket_label(b: &Bucket, unit: Unit, newest: bool) -> String {
    let so_far = if newest { " · so far" } else { "" };
    match unit {
        Unit::Day => format::day_date(b.first),
        Unit::Week if b.first.month() == b.last.month() => {
            format!("{} – {}", format::short_date(b.first), b.last.day())
        }
        Unit::Week => format!("{} – {}", format::short_date(b.first), format::short_date(b.last)),
        Unit::Month => format!("{}{so_far}", b.first.format("%b %Y")),
        Unit::Quarter => format!("Q{} {}{so_far}", b.first.month0() / 3 + 1, b.first.year()),
    }
}

/// How a label under the x axis sits on its point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    /// Starts at `x`: the first date, at the start of the line.
    Left,
    /// Centred on `x`, then moved as far as needed to stay over the line.
    Centre,
    /// Ends at `x`: the last date (today), at the end of the line.
    Right,
}

/// A label under the x axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    pub label: String,
    /// Its point, chart pixels; see `align`.
    pub x: f32,
    pub align: Align,
    /// Where it starts and how wide it is, as measured here (10 px text).
    /// The window places it with the text's own
    /// width, by `x` and `align`, inside the line the same way.
    pub left: f32,
    pub width: f32,
}

/// Width of a 10 px label under the chart.
pub fn tick_width(label: &str) -> f32 {
    label.chars().count() as f32 * 5.6 + 2.0
}

/// One point of the chart, shown while the pointer is near it.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartDay {
    /// `Sun, Oct 11`, `Nov 3 – 9`, `Dec 2026 · so far`: see `bucket_label`.
    pub date: String,
    /// Where the point is, chart pixels.
    pub x: f32,
    /// Height (chart pixels) and tokens (`884M`) per line, as `Chart::lines`.
    pub points: Vec<(f32, String)>,
    /// Left of the hover card, chart pixels: see `card_left`.
    pub card_left: f32,
    /// Top of the hover card, chart pixels: see `card_top`.
    pub card_top: f32,
}

/// Width of the hover card, and the room between it and the guide. 132
/// holds the longest date (`May 2026 · so far`, 90 px of 110 inside) and
/// the longest model name beside the widest value (`Sonnet 4.5` and
/// `444.4B`: 54 + 37 of 91 px), as Slint measures them.
pub const CARD_WIDTH: f32 = 132.0;
pub const CARD_GAP: f32 = 12.0;
/// The least room between the hover card and the guide, where `CARD_GAP`
/// fits on neither side: the dots reach 4.5 px from the guide.
pub const CARD_GAP_MIN: f32 = 8.0;
/// How far the hover card may reach past the chart's sides: the inside of
/// the Models card's border is 14 px out (ui/models.slint: 9 px padding and
/// 6 more, less the 1 px border), and the card keeps 6 px from it.
pub const CARD_BOX: f32 = 8.0;
/// The least room between the hover card's bottom and the zero line.
pub const CARD_FLOOR: f32 = 8.0;

/// Left of the hover card for the guide at `x` in a chart `width` wide,
/// from `CARD_BOX` left of the chart to
/// `CARD_BOX` right of it (6 px inside the Models card's border):
/// `CARD_GAP` right of the guide where that fits, else as far left of it
/// where that fits. Where neither fits (Spacious tank, 270 wide, the guide
/// between x 134 and 136), on the side with more room, against that edge:
/// closer to the guide, but `CARD_GAP_MIN` away at least (11 px there). It
/// never covers the guide or its dots. Whole pixels, as the design.
pub fn card_left(x: f32, width: f32) -> f32 {
    let (lo, hi) = (-CARD_BOX, width + CARD_BOX);
    let right = x + CARD_GAP;
    let left = x - CARD_GAP - CARD_WIDTH;
    if right + CARD_WIDTH <= hi {
        right.round()
    } else if left >= lo {
        left.round()
    } else if hi - x >= x - lo {
        // A chart too narrow for even that would leave the box, never cover the guide.
        (hi - CARD_WIDTH).round().max((x + CARD_GAP_MIN).ceil())
    } else {
        lo.round().min((x - CARD_GAP_MIN - CARD_WIDTH).floor())
    }
}

/// Height of the hover card: its date, then a row per line.
pub fn card_height(rows: usize) -> f32 {
    34.0 + 19.0 * rows as f32
}

/// Top of the hover card for points at heights `ys`:
/// its middle level with the highest point, kept inside the
/// chart, no higher than −2 px and its bottom at least `CARD_FLOOR` above
/// the zero line `bottom`. Whole pixels, as the design.
pub fn card_top(ys: &[f32], bottom: f32) -> f32 {
    let height = card_height(ys.len());
    let highest = ys.iter().copied().fold(f32::INFINITY, f32::min);
    if !highest.is_finite() {
        return -2.0;
    }
    (highest - height / 2.0).min(bottom - CARD_FLOOR - height).max(-2.0).round()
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
    /// Small marks under the axis at the labelled Januaries (months and
    /// quarters), chart pixels.
    pub marks: Vec<f32>,
    /// Every point of the range, oldest first.
    pub days: Vec<ChartDay>,
    pub unit: Unit,
    /// Beside the title: `2026`, or `2024–2026` across New Year.
    pub year: String,
}

impl Chart {
    /// For screen readers: `Tokens per week by model`, or with the focused
    /// model `Tokens per day, Opus 5.5`.
    pub fn label(&self, focused: Option<&str>) -> String {
        match focused {
            Some(name) => format!("Tokens per {}, {name}", self.unit.name()),
            None => format!("Tokens per {} by model", self.unit.name()),
        }
    }
}

/// Labels under the x axis for the points `buckets` at `x(i)`, in a chart
/// `width` wide whose line starts at `PLOT_X`.
/// Each stays between the start and the end of the line.
/// - Per day: four dates (start, ⅓, ⅔, end); the first starts at the start
///   of the line, the last (today) ends at its end, the others are centred.
/// - Per week: the month where a week ends in a new one. Per month or
///   quarter: the year at each January, with a mark. Centred on their point;
///   when too close, every k-th (the smallest k that leaves 14 px between
///   them), so they stay evenly spaced.
/// - A label in between that still comes within 6 px of the one before is
///   left out; the first and the last date always show.
///
/// Returns the labels and the marks.
pub fn ticks(buckets: &[Bucket], unit: Unit, x: impl Fn(usize) -> f32, width: f32) -> (Vec<Tick>, Vec<f32>) {
    let nb = buckets.len();
    if nb == 0 {
        return (Vec::new(), Vec::new());
    }
    // (point, label, mark)
    let mut cand: Vec<(usize, String, bool)> = match unit {
        Unit::Day => {
            let third = |k: f32| ((nb - 1) as f32 * k / 3.0).round() as usize;
            let mut at: Vec<usize> = Vec::new();
            for i in [0, third(1.0), third(2.0), nb - 1] {
                if !at.contains(&i) {
                    at.push(i);
                }
            }
            at.into_iter()
                .map(|i| (i, format::short_date(buckets[i].first), false))
                .collect()
        }
        Unit::Week => buckets
            .iter()
            .enumerate()
            .filter(|(i, b)| *i == 0 || b.last.month() != buckets[i - 1].last.month())
            .map(|(i, b)| (i, b.last.format("%b").to_string(), false))
            .collect(),
        Unit::Month | Unit::Quarter => buckets
            .iter()
            .enumerate()
            .filter(|(_, b)| b.first.month() == 1)
            .map(|(i, b)| (i, b.first.year().to_string(), true))
            .collect(),
    };
    if cand.len() > 2 && unit != Unit::Day {
        let gap = cand
            .windows(2)
            .map(|w| x(w[1].0) - x(w[0].0))
            .fold(f32::INFINITY, f32::min);
        let need = cand.iter().map(|c| tick_width(&c.1)).fold(0.0, f32::max) + 14.0;
        let k = ((need / gap).ceil() as usize).max(1);
        cand = cand.into_iter().enumerate().filter(|(j, _)| j % k == 0).map(|(_, c)| c).collect();
    }
    let last_j = cand.len() - 1;
    let mut ticks: Vec<(Tick, bool)> = Vec::new();
    for (j, (i, label, mark)) in cand.into_iter().enumerate() {
        let w = tick_width(&label);
        let at = x(i);
        let (anchor, align, left) = match unit {
            Unit::Day if j == 0 => (PLOT_X, Align::Left, PLOT_X),
            Unit::Day if j == last_j => (width, Align::Right, width - w),
            _ => (at, Align::Centre, at - w / 2.0),
        };
        let left = left.min(width - w).max(PLOT_X);
        let pin = unit == Unit::Day && j == last_j && j > 0;
        let mut keep = true;
        while let Some((prev, _)) = ticks.last() {
            if prev.left + prev.width + 6.0 <= left {
                break;
            }
            if pin && ticks.len() > 1 {
                ticks.pop();
            } else {
                keep = false;
                break;
            }
        }
        if keep {
            let tick = Tick {
                label,
                x: anchor,
                align,
                left,
                width: w,
            };
            ticks.push((tick, mark));
        }
    }
    let marks = ticks
        .iter()
        .filter(|(_, mark)| *mark)
        .map(|(t, _)| t.x)
        .collect();
    (ticks.into_iter().map(|(t, _)| t).collect(), marks)
}

/// Line chart of tokens per day, week, month or quarter:
/// `range` and its length pick the unit (`Unit::of`); a point is the
/// total of its days. `focus` is an index into the models: only that line
/// is drawn and the y axis fits it. `size`: see `chart_size`.
pub fn chart(daily: &[DayPoint], model_count: usize, focus: Option<usize>, size: (f32, f32), range: Range) -> Chart {
    let n = daily.len();
    if n == 0 || model_count == 0 {
        return Chart::default();
    }
    let unit = Unit::of(range, n);
    let buckets = buckets(daily[0].date, n, unit);
    let nb = buckets.len();
    let shown: Vec<usize> = match focus {
        Some(i) if i < model_count => vec![i],
        _ => (0..model_count).rev().collect(),
    };
    let lead = *shown.last().unwrap_or(&0);
    let sums: Vec<Vec<u64>> = (0..model_count)
        .map(|m| {
            buckets
                .iter()
                .map(|b| {
                    daily[b.from..=b.to]
                        .iter()
                        .map(|d| d.tokens.get(m).copied().unwrap_or(0))
                        .sum()
                })
                .collect()
        })
        .collect();
    let value = |i: usize, m: usize| sums[m][i];
    let max = shown
        .iter()
        .flat_map(|&m| sums[m].iter().copied())
        .max()
        .unwrap_or(0);

    let (width, bottom) = (size.0, size.1 - PLOT_MARGIN);
    let plot_w = width - PLOT_X;
    let x = |i: usize| {
        if nb == 1 {
            PLOT_X + plot_w * i as f32
        } else {
            PLOT_X + plot_w * i as f32 / (nb - 1) as f32
        }
    };
    // Any value above 0 stands at least `MIN_HEIGHT` above the zero line, so
    // a model with tiny usage shows small bumps, not a flat line.
    let y = |v: u64| {
        if max == 0 {
            return bottom;
        }
        let h = (bottom - PLOT_MARGIN) * (v as f64 / max as f64) as f32;
        bottom - if v > 0 { h.max(MIN_HEIGHT) } else { h }
    };
    let path = |m: usize| {
        // A single point still gets a visible line across the plot.
        if nb == 1 {
            let v = y(value(0, m));
            return format!("M{:.1} {v:.1} L{:.1} {v:.1}", x(0), x(1));
        }
        let points: Vec<(f32, f32)> = (0..nb).map(|i| (x(i), y(value(i, m)))).collect();
        monotone(&points)
    };

    let lines: Vec<ChartLine> = shown
        .iter()
        .map(|&m| ChartLine {
            model: m,
            commands: path(m),
        })
        .collect();
    let right = if nb == 1 { x(1) } else { x(nb - 1) };
    let area = format!(
        "{} L{right:.1} {bottom:.1} L{PLOT_X:.1} {bottom:.1} Z",
        path(lead)
    );

    let (ticks, marks) = ticks(&buckets, unit, x, width);

    let days = buckets
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let points: Vec<(f32, String)> = shown
                .iter()
                .map(|&m| (y(value(i, m)), format::short(value(i, m))))
                .collect();
            let ys: Vec<f32> = points.iter().map(|p| p.0).collect();
            ChartDay {
                date: bucket_label(b, unit, i == nb - 1),
                x: x(i),
                card_left: card_left(x(i), width),
                card_top: card_top(&ys, bottom),
                points,
            }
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
        marks,
        days,
        unit,
        year: years(buckets[0].first, buckets[nb - 1].last),
    }
}

/// Month name above the heatmap column that holds its first day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonthLabel {
    pub label: String,
    /// Column (week), 0 = oldest.
    pub week: usize,
}

/// Activity heatmap of one size (`Metrics` in ui/theme.slint): a day's box
/// and the distance from one column to the next, logical pixels.
pub fn heat_cell(size: WidgetSize) -> (f32, f32) {
    match size {
        WidgetSize::Compact => (12.0, 14.0),
        WidgetSize::Standard => (12.0, 16.0),
        WidgetSize::Spacious => (23.0, 27.0),
    }
}

/// Width of a month label (11 px), about.
fn label_width(label: &str) -> f32 {
    label.chars().count() as f32 * 6.2
}

/// Month labels of 15 weeks from `start` (a Sunday), for columns `pitch`
/// apart: over the column that holds the 1st
/// of the month (if that day has come); over the first column too if its
/// month goes on for at least 3 columns or began in that week. Never past
/// the last column: the last one is pulled in (ui/stats.slint does that
/// with its real width). Labels less than 14 px apart: the one in between
/// goes, the first and the last stay.
pub fn month_labels(start: NaiveDate, today: NaiveDate, pitch: f32, cell: f32) -> Vec<MonthLabel> {
    let day = |i: i64| start + Duration::days(i);
    let mut months: Vec<MonthLabel> = (0..HEATMAP_WEEKS)
        .filter_map(|week| {
            let saturday = day(week as i64 * 7 + 6);
            let shown = if week == 0 {
                day(20).month() == saturday.month() || saturday.day() <= 7
            } else {
                day(week as i64 * 7 - 1).month() != saturday.month()
            };
            let first = saturday.with_day(1)?;
            (shown && (week == 0 || first <= today)).then(|| MonthLabel {
                label: saturday.format("%b").to_string(),
                week,
            })
        })
        .collect();
    let grid = HEATMAP_WEEKS as f32 * pitch - (pitch - cell);
    let x = |m: &MonthLabel| (m.week as f32 * pitch).min(grid - label_width(&m.label));
    let mut i = 0;
    while i + 1 < months.len() {
        if x(&months[i + 1]) - x(&months[i]) >= label_width(&months[i].label) + 14.0 {
            i += 1;
        } else if i + 2 < months.len() {
            months.remove(i + 1);
        } else if i > 0 {
            months.remove(i);
            i -= 1;
        } else {
            i += 1;
        }
    }
    months
}

/// `Aug 23 – Dec 2`.
pub fn date_span(first: NaiveDate, last: NaiveDate) -> String {
    format!("{} – {}", format::short_date(first), format::short_date(last))
}

/// `2026`, or `2025–2026` across New Year.
pub fn years(first: NaiveDate, last: NaiveDate) -> String {
    if first.year() == last.year() {
        first.year().to_string()
    } else {
        format!("{}–{}", first.year(), last.year())
    }
}

/// How the Activity card shows the Stats range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    /// All time: 15 weeks, a page at a time.
    Weeks,
    /// Last 30 days: a month-style calendar.
    Month,
    /// Last 7 days: seven tiles.
    Week,
}

/// One day of the Activity card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityDay {
    pub date: NaiveDate,
    /// 0–4; `None` for days after today (not drawn).
    pub level: Option<u8>,
    pub tip: DayTip,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityView {
    pub kind: ActivityKind,
    /// Weeks: 105, index `week * 7 + weekday`. Month: the 30 days. Week:
    /// the 7 days. Oldest first.
    pub days: Vec<ActivityDay>,
    /// Month: empty cells before the first day, its weekday (Sunday 0).
    pub lead: usize,
    /// Weeks: the month names.
    pub months: Vec<MonthLabel>,
    /// Next to the title: `2026`, `2025–2026`.
    pub year: String,
    /// Bottom right: `Aug 23 – Dec 2`.
    pub span: String,
    /// Weeks: ‹ and › lead somewhere.
    pub older: bool,
    pub newer: bool,
}

/// The Activity card for the snapshot's Stats range. `size`: the month
/// labels' spacing.
pub fn activity(s: &Snapshot, today: NaiveDate, size: WidgetSize) -> ActivityView {
    let day = |i: usize| {
        let date = s.heatmap_start + Duration::days(i as i64);
        let total = s.heatmap_days.get(i).copied().unwrap_or_default();
        ActivityDay {
            date,
            level: (date <= today).then_some(s.heatmap[i]),
            tip: day_tip(date, total),
        }
    };
    let (kind, days) = match s.stats_range {
        Range::AllTime => (ActivityKind::Weeks, 30usize),
        Range::Last30Days => (ActivityKind::Month, 30),
        Range::Last7Days => (ActivityKind::Week, 7),
    };
    if kind == ActivityKind::Weeks {
        let (cell, pitch) = heat_cell(size);
        let last = (s.heatmap_start + Duration::days(HEATMAP_DAYS as i64 - 1)).min(today);
        return ActivityView {
            kind,
            days: (0..HEATMAP_DAYS).map(day).collect(),
            lead: 0,
            months: month_labels(s.heatmap_start, today, pitch, cell),
            year: years(s.heatmap_start, last),
            span: date_span(s.heatmap_start, last),
            older: s.heatmap_page < s.heatmap_last_page,
            newer: s.heatmap_page > 0,
        };
    }
    // The newest page holds them, with its levels.
    let first = today - Duration::days(days as i64 - 1);
    let from = (first - s.heatmap_start).num_days().max(0) as usize;
    ActivityView {
        kind,
        days: (from..from + days).filter(|&i| i < HEATMAP_DAYS).map(day).collect(),
        lead: first.weekday().num_days_from_sunday() as usize,
        months: Vec::new(),
        year: years(first, today),
        span: date_span(first, today),
        older: false,
        newer: false,
    }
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

    /// The chart of Standard.
    const SIZE: (f32, f32) = (310.0, 96.0);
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
        assert!(both.session && both.week);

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
        let c = chart(&daily, 2, None, SIZE, Range::AllTime);
        // Smaller model first, biggest drawn last.
        assert_eq!(
            c.lines.iter().map(|l| l.model).collect::<Vec<_>>(),
            vec![1, 0]
        );
        assert_eq!(c.area_model, 0);
        assert_eq!((c.y_max.as_str(), c.y_mid.as_str()), ("400", "200"));
        let big = &c.lines[1].commands;
        assert!(big.starts_with("M34.0 69.0 C"), "{big}");
        assert!(big.contains(" 73.4 6.0 C") && big.contains(" 112.9 90.0 C"), "{big}");
        assert!(c.area.ends_with("L310.0 90.0 L34.0 90.0 Z"));
        // 8 days: per day, ticks at days 0, ⅓, ⅔ and the last.
        assert_eq!(c.unit, Unit::Day);
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Oct 1", "Oct 3", "Oct 6", "Oct 8"]);
        assert_eq!(c.year, "2026");
        assert_eq!(c.label(None), "Tokens per day by model");
        assert_eq!(c.label(Some("Opus 5.5")), "Tokens per day, Opus 5.5");

        // Hovering a day: the values in the order of the lines.
        assert_eq!(c.days.len(), 8);
        assert_eq!((c.days[0].date.as_str(), c.days[0].x), ("Thu, Oct 1", 34.0));
        assert_eq!(c.days[7].x, 310.0);
        assert_eq!(
            c.days[1].points,
            // 20 of 400 would be 4.2 px high: `MIN_HEIGHT`.
            [(90.0 - MIN_HEIGHT, "20".to_string()), (6.0, "400".to_string())]
        );

        // Focus on the small model: the y axis fits it.
        let c = chart(&daily, 2, Some(1), SIZE, Range::AllTime);
        assert_eq!(c.days[2].points, [(6.0, "40".to_string())]);
        assert_eq!(c.lines.len(), 1);
        assert_eq!((c.lines[0].model, c.area_model), (1, 1));
        assert_eq!(c.y_max, "40");
        assert!(c.lines[0].commands.contains(" 112.9 6.0 C"));
    }

    #[test]
    fn chart_edge_cases() {
        assert_eq!(chart(&[], 2, None, SIZE, Range::AllTime), Chart::default());
        let one = chart(&points(&[[5, 0]]), 1, None, SIZE, Range::AllTime);
        assert_eq!(one.lines[0].commands, "M34.0 6.0 L310.0 6.0");
        assert_eq!(one.ticks.len(), 1);
        assert_eq!((one.ticks[0].align, one.ticks[0].left), (Align::Left, PLOT_X));
        let zero = chart(&points(&[[0, 0], [0, 0]]), 2, None, SIZE, Range::AllTime);
        assert_eq!(zero.y_max, "");
        assert!(zero.lines[0].commands.contains("90.0"));
    }

    /// The points of `commands` (an M and cubic Cs, as `monotone` writes
    /// them): every segment sampled at 64 steps, with its two end points.
    fn sample(commands: &str) -> Vec<((f32, f32), (f32, f32), Vec<(f32, f32)>)> {
        let mut parts = commands.split_whitespace();
        let num = |s: Option<&str>| s.unwrap().trim_start_matches(['M', 'C']).parse::<f32>().unwrap();
        let mut at = (num(parts.next()), num(parts.next()));
        let mut out = Vec::new();
        while let Some(first) = parts.next() {
            assert!(first.starts_with('C'), "{commands}");
            let c1 = (num(Some(first)), num(parts.next()));
            let c2 = (num(parts.next()), num(parts.next()));
            let end = (num(parts.next()), num(parts.next()));
            let curve = (0..=64)
                .map(|i| {
                    let t = i as f32 / 64.0;
                    let u = 1.0 - t;
                    let f = |a: f32, b: f32, c: f32, d: f32| {
                        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
                    };
                    (f(at.0, c1.0, c2.0, end.0), f(at.1, c1.1, c2.1, end.1))
                })
                .collect();
            out.push((at, end, curve));
            at = end;
        }
        out
    }

    #[test]
    fn chart_curve_stays_between_its_points() {
        // Spikes, plateaus, a lone day and long runs of 0, as real usage.
        let values = [
            0, 0, 900, 0, 0, 50, 0, 800, 790, 795, 0, 3, 0, 400, 1000, 20, 0, 0, 0, 600, 0,
        ];
        let daily: Vec<DayPoint> = values
            .iter()
            .enumerate()
            .map(|(i, &v)| DayPoint {
                date: NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() + Duration::days(i as i64),
                tokens: vec![v],
            })
            .collect();
        let bottom = SIZE.1 - PLOT_MARGIN;
        let c = chart(&daily, 1, None, SIZE, Range::AllTime);
        let segments = sample(&c.lines[0].commands);
        assert_eq!(segments.len(), values.len() - 1);
        for (i, (a, b, curve)) in segments.iter().enumerate() {
            // Through every point, exactly where the hover's dot is.
            assert!((a.1 - c.days[i].points[0].0).abs() <= 0.051, "point {i}");
            assert!((b.1 - c.days[i + 1].points[0].0).abs() <= 0.051, "point {}", i + 1);
            let (low, high) = (a.1.min(b.1), a.1.max(b.1));
            for &(px, py) in curve {
                // Never under the zero line, never over the peak (y grows down).
                assert!(py <= bottom + 0.06, "segment {i} dips to {py}");
                assert!(py >= PLOT_MARGIN - 0.06, "segment {i} overshoots to {py}");
                // Between the heights of its two points: no bump of its own.
                assert!((low - 0.06..=high + 0.06).contains(&py), "segment {i}: {py} not in {low}..{high}");
                assert!((a.0 - 0.06..=b.0 + 0.06).contains(&px));
            }
        }
        // The area under the line is the same curve.
        assert!(c.area.starts_with(&c.lines[0].commands));
    }

    #[test]
    fn monotone_curve_shapes() {
        assert_eq!(monotone(&[]), "");
        assert_eq!(monotone(&[(1.0, 2.0)]), "M1.0 2.0");
        // Two points: a straight line.
        assert_eq!(monotone(&[(0.0, 10.0), (30.0, 40.0)]), "M0.0 10.0 C10.0 20.0 20.0 30.0 30.0 40.0");
        // A peak and a flat run are level at the turn.
        assert_eq!(
            monotone(&[(0.0, 90.0), (30.0, 6.0), (60.0, 90.0), (90.0, 90.0)]),
            "M0.0 90.0 C10.0 62.0 20.0 6.0 30.0 6.0 C40.0 6.0 50.0 90.0 60.0 90.0 C70.0 90.0 80.0 90.0 90.0 90.0"
        );
    }

    #[test]
    fn card_top_follows_the_highest_point() {
        // Spacious with 3 models: 180 px high, zero line at 174, card 91.
        let bottom = 174.0;
        assert_eq!(card_height(3), 91.0);
        // A high point: the card would start above the chart, so at -2.
        assert_eq!(card_top(&[6.0, 170.0, 174.0], bottom), -2.0);
        // In the middle: its middle level with the point (100 - 45.5).
        assert_eq!(card_top(&[100.0, 171.0, 174.0], bottom), 55.0);
        // A low point: its bottom 8 px above the zero line (174 - 8 - 91),
        // also with every value 0.
        assert_eq!(card_top(&[168.0, 174.0, 174.0], bottom), 75.0);
        assert_eq!(card_top(&[174.0, 174.0, 174.0], bottom), 75.0);
        // Just above that: level with the point (124 - 45.5 = 78.5 > 75 is
        // too low; 110 - 45.5 = 64.5 is not).
        assert_eq!(card_top(&[124.0, 174.0, 174.0], bottom), 75.0);
        assert_eq!(card_top(&[110.0, 174.0, 174.0], bottom), 65.0);
        // Several models: the highest point counts, wherever it is listed.
        assert_eq!(card_top(&[174.0, 120.0, 150.0], bottom), 75.0);
        assert_eq!(card_top(&[150.0, 174.0, 120.0], bottom), 75.0);
        // One model: a smaller card (53 px), centred on 120.
        assert_eq!(card_top(&[120.0], bottom), 94.0);
        // Standard: 96 px high, zero line at 90, 3 rows: the card is
        // nearly as high as the chart, so it stays at the top.
        assert_eq!(card_top(&[6.0, 90.0, 90.0], 90.0), -2.0);
        assert_eq!(card_top(&[90.0, 90.0, 90.0], 90.0), -2.0);
        // Whole pixels; no points at all: the top.
        assert_eq!(card_top(&[60.3], 174.0), 34.0);
        assert_eq!(card_top(&[], 174.0), -2.0);
    }

    #[test]
    fn chart_days_carry_the_card_top() {
        // Spacious tank, 3 models (`chart_size`): 270 x 180.
        let size = chart_size(WidgetSize::Spacious, false, 3);
        assert_eq!(size, (270.0, 180.0));
        let daily: Vec<DayPoint> = [[1000, 10, 0], [0, 0, 0], [400, 300, 5], [20, 1, 0]]
            .iter()
            .enumerate()
            .map(|(i, v)| DayPoint {
                date: NaiveDate::from_ymd_opt(2026, 10, 1).unwrap() + Duration::days(i as i64),
                tokens: v.to_vec(),
            })
            .collect();
        let c = chart(&daily, 3, None, size, Range::AllTime);
        let tops: Vec<f32> = c.days.iter().map(|d| d.card_top).collect();
        // Peak: top. Nothing: 8 px above the zero line. 400 of 1000: y
        // 106.8, so 61.3 rounds to 61. 20 of 1000: 6 px high, low: 8 px
        // above the zero line.
        assert_eq!(tops, [-2.0, 75.0, 61.0, 75.0]);
        // Each is `card_top` of that day's points.
        for d in &c.days {
            let ys: Vec<f32> = d.points.iter().map(|p| p.0).collect();
            assert_eq!(d.card_top, card_top(&ys, 174.0));
        }
        // Focus on one model: a one-row card (53 px) follows that line.
        let c = chart(&daily, 3, Some(1), size, Range::AllTime);
        // 10 of 300: 6 px high, y 168; its middle would put the bottom too
        // low, so 174 - 8 - 53 = 113.
        assert_eq!(c.days[0].card_top, 113.0);
        assert_eq!(c.days[2].card_top, -2.0);
        // Standard keeps the card at the top.
        let c = chart(&daily, 3, None, chart_size(WidgetSize::Standard, false, 3), Range::AllTime);
        assert!(c.days.iter().all(|d| d.card_top == -2.0), "{:?}", c.days.iter().map(|d| d.card_top).collect::<Vec<_>>());
    }

    /// Which of the three cases of `card_left` the guide at `x` takes (by
    /// the room on each side), and the room between the card and the guide.
    fn card_case(x: f32, width: f32) -> (u8, f32) {
        let l = card_left(x, width);
        let gap = if l > x { l - x } else { x - (l + CARD_WIDTH) };
        let case = if x + CARD_GAP + CARD_WIDTH <= width + CARD_BOX {
            1
        } else if x - CARD_GAP - CARD_WIDTH >= -CARD_BOX {
            2
        } else {
            3
        };
        (case, gap)
    }

    #[test]
    fn card_left_standard() {
        // 280 wide, the card from -8 to 288 (6 px inside the Models card).
        // 1. Right of the guide where it fits, also out of the chart.
        assert_eq!(card_left(34.0, 280.0), 46.0);
        assert_eq!(card_left(128.0, 280.0), 140.0);
        assert_eq!(card_left(144.0, 280.0), 156.0);
        assert_eq!(card_case(144.0, 280.0), (1, 12.0));
        // 2. Then left of it (x 145: Last 30 days, Nov 22 was at 144).
        assert_eq!(card_left(145.0, 280.0), 1.0);
        assert_eq!(card_left(152.0, 280.0), 8.0);
        assert_eq!(card_left(280.0, 280.0), 136.0);
        assert_eq!(card_case(145.0, 280.0), (2, 12.0));
        // 3. Never: one side always has room for 12 px.
        for k in 0..=((280.0 - PLOT_X) * 10.0) as i32 {
            let x = PLOT_X + k as f32 / 10.0;
            assert_ne!(card_case(x, 280.0).0, 3, "guide {x}");
        }
    }

    #[test]
    fn card_left_spacious() {
        // Tank, 270 wide, the card from -8 to 278.
        // 1. Right of the guide while it fits.
        assert_eq!(card_left(34.0, 270.0), 46.0);
        assert_eq!(card_left(134.0, 270.0), 146.0);
        assert_eq!(card_case(134.0, 270.0), (1, 12.0));
        // 2. Left of it once it fits there.
        assert_eq!(card_left(136.0, 270.0), -8.0);
        assert_eq!(card_left(270.0, 270.0), 126.0);
        assert_eq!(card_case(136.0, 270.0), (2, 12.0));
        // 3. Between: against the edge on the side with more room, closer
        // to the guide, 11 px at the closest. At 135 the 140 px card reached
        // 284, against the Models card's border.
        assert_eq!(card_left(134.5, 270.0), 146.0);
        assert_eq!(card_case(134.5, 270.0), (3, 11.5));
        assert_eq!(card_left(135.0, 270.0), 146.0);
        assert_eq!(card_case(135.0, 270.0), (3, 11.0));
        assert_eq!(card_left(135.5, 270.0), -8.0);
        assert_eq!(card_case(135.5, 270.0), (3, 11.5));
        // Every case 3 there: x 134 to 136, 11 px from the guide at least.
        let mut threes = Vec::new();
        for k in 0..=((270.0 - PLOT_X) * 10.0) as i32 {
            let x = PLOT_X + k as f32 / 10.0;
            let (case, gap) = card_case(x, 270.0);
            if case == 3 {
                assert!(x > 134.0 && x < 136.0 && gap >= 11.0, "guide {x}, {gap} px");
                threes.push(x);
            }
        }
        assert_eq!(threes.len(), 19, "{threes:?}");
        // Bar, 430 wide, the card from -8 to 438: always 12 px on one side.
        assert_eq!(card_left(200.0, 430.0), 212.0);
        assert_eq!(card_left(294.0, 430.0), 306.0);
        assert_eq!(card_left(295.0, 430.0), 151.0);
        assert_eq!(card_left(300.0, 430.0), 156.0);
        for k in 0..=((430.0 - PLOT_X) * 10.0) as i32 {
            let x = PLOT_X + k as f32 / 10.0;
            assert_ne!(card_case(x, 430.0).0, 3, "guide {x}");
        }
    }

    #[test]
    fn card_left_inside_the_models_card() {
        // Every guide of every chart: 6 px inside the Models card, never
        // over the guide; 12 px (half a pixel for the rounding) where one side
        // has room for it, else on the side with more room, 8 px at least.
        for width in [280.0f32, 270.0, 430.0] {
            let (lo, hi) = (-CARD_BOX, width + CARD_BOX);
            for k in 0..=((width - PLOT_X) * 10.0) as i32 {
                let x = PLOT_X + k as f32 / 10.0;
                let l = card_left(x, width);
                assert_eq!(l, l.round(), "{width}: guide {x}");
                assert!(l >= lo && l + CARD_WIDTH <= hi, "{width}: guide {x}, card at {l}");
                let (case, gap) = card_case(x, width);
                assert!(gap >= CARD_GAP_MIN, "{width}: guide {x}, card at {l}, {gap} px away");
                let right = l > x;
                match case {
                    1 => assert!(right && (gap - CARD_GAP).abs() <= 0.5, "{width}: guide {x}, card at {l}"),
                    2 => assert!(!right && (gap - CARD_GAP).abs() <= 0.5, "{width}: guide {x}, card at {l}"),
                    _ => {
                        // The side with more room, against the Models card's edge.
                        assert_eq!(right, hi - x >= x - lo, "{width}: guide {x}");
                        assert_eq!(if right { l + CARD_WIDTH } else { l }, if right { hi } else { lo });
                    }
                }
            }
        }
    }

    #[test]
    fn chart_days_carry_the_card_left() {
        let daily = points(&[[5, 1], [3, 0], [4, 2], [1, 1], [2, 0]]);
        let c = chart(&daily, 2, None, (280.0, 96.0), Range::AllTime);
        // x 34, 95.5, 157, 218.5, 280.
        let lefts: Vec<f32> = c.days.iter().map(|d| d.card_left).collect();
        assert_eq!(lefts, [46.0, 108.0, 13.0, 75.0, 136.0]);
        for d in &c.days {
            assert_eq!(d.card_left, card_left(d.x, 280.0));
        }
    }

    #[test]
    fn chart_tiny_values_stand_6px_high() {
        // 0.0001 % of the biggest day: still 6 px; 0 stays on the zero line.
        let daily = points(&[[1_000_000, 1], [0, 0], [500_000, 0], [2, 0]]);
        let bottom = SIZE.1 - PLOT_MARGIN;
        let c = chart(&daily, 2, None, SIZE, Range::AllTime);
        let small: Vec<f32> = c.days.iter().map(|d| d.points[0].0).collect();
        assert_eq!(small, [bottom - MIN_HEIGHT, bottom, bottom, bottom]);
        let big: Vec<f32> = c.days.iter().map(|d| d.points[1].0).collect();
        assert_eq!(big, [PLOT_MARGIN, bottom, bottom - 42.0, bottom - MIN_HEIGHT]);
        // The hover keeps the real numbers.
        assert_eq!(c.days[0].points[0].1, "1");
        assert_eq!(c.days[3].points[1].1, "2");
        assert!(c.lines[0].commands.starts_with(&format!("M34.0 {:.1} C", bottom - MIN_HEIGHT)));
        // A value bigger than 6 px keeps its own height.
        let c = chart(&points(&[[100, 0], [10, 0]]), 1, None, SIZE, Range::AllTime);
        assert!((c.days[1].points[0].0 - (bottom - 8.4)).abs() < 1e-4);
    }

    /// `days` days up to `today`, one model, `per_day` tokens each day.
    fn history(today: NaiveDate, days: i64, per_day: u64) -> Vec<DayPoint> {
        (0..days)
            .map(|i| DayPoint {
                date: today - Duration::days(days - 1 - i),
                tokens: vec![per_day],
            })
            .collect()
    }

    /// Every label starts at or after the line's start and ends at or before
    /// its end, and no two come within 6 px.
    fn inside_the_line(c: &Chart, width: f32) {
        for t in &c.ticks {
            assert!(t.left >= PLOT_X - 0.01, "{} starts at {}", t.label, t.left);
            assert!(t.left + t.width <= width + 0.01, "{} ends at {}", t.label, t.left + t.width);
        }
        for w in c.ticks.windows(2) {
            assert!(w[0].left + w[0].width + 6.0 <= w[1].left + 0.01, "{} and {}", w[0].label, w[1].label);
        }
    }

    #[test]
    fn unit_from_the_range_length() {
        assert_eq!(Unit::of(Range::AllTime, 1), Unit::Day);
        assert_eq!(Unit::of(Range::AllTime, 90), Unit::Day);
        assert_eq!(Unit::of(Range::AllTime, 91), Unit::Week);
        assert_eq!(Unit::of(Range::AllTime, 366), Unit::Week);
        assert_eq!(Unit::of(Range::AllTime, 367), Unit::Month);
        assert_eq!(Unit::of(Range::AllTime, 1830), Unit::Month);
        assert_eq!(Unit::of(Range::AllTime, 1831), Unit::Quarter);
        // Last 30 and Last 7 days: always per day.
        assert_eq!(Unit::of(Range::Last30Days, 30), Unit::Day);
        assert_eq!(Unit::of(Range::Last7Days, 7), Unit::Day);
        assert_eq!(Unit::of(Range::Last30Days, 400), Unit::Day);
        // Never more than about 90 points.
        for days in [90usize, 91, 200, 366, 367, 1000, 1830, 1831, 3650] {
            let unit = Unit::of(Range::AllTime, days);
            let n = buckets(date(2020, 1, 1), days, unit).len();
            assert!(n <= 92, "{days} days per {}: {n} points", unit.name());
        }
    }

    #[test]
    fn weeks_count_back_from_today() {
        // 100 days up to Wednesday Dec 2, 2026.
        let today = date(2026, 12, 2);
        let first = today - Duration::days(99);
        let b = buckets(first, 100, Unit::Week);
        assert_eq!(b.len(), 15);
        // The newest ends today, seven days long.
        let last = b[b.len() - 1];
        assert_eq!((last.first, last.last), (date(2026, 11, 26), today));
        // Each the day after the one before, none longer than 7 days.
        for w in b.windows(2) {
            assert_eq!(w[0].last + Duration::days(1), w[1].first);
            assert_eq!(w[0].to + 1, w[1].from);
        }
        assert!(b.iter().all(|x| x.to - x.from < 7));
        // The oldest takes what is left: 100 = 14 × 7 + 2.
        assert_eq!((b[0].first, b[0].from, b[0].to), (first, 0, 1));
        assert_eq!(bucket_label(&b[13], Unit::Week, false), "Nov 19 – 25");
        assert_eq!(bucket_label(&b[12], Unit::Week, false), "Nov 12 – 18");
        // Across two months; no "so far" for weeks.
        let across = buckets(date(2026, 10, 27), 7, Unit::Week)[0];
        assert_eq!(bucket_label(&across, Unit::Week, true), "Oct 27 – Nov 2");
    }

    #[test]
    fn months_and_quarters_are_calendar_ones() {
        // Oct 15, 2024 to Dec 2, 2026.
        let first = date(2024, 10, 15);
        let today = date(2026, 12, 2);
        let n = (today - first).num_days() as usize + 1;
        let m = buckets(first, n, Unit::Month);
        assert_eq!(m.len(), 27);
        assert_eq!((m[0].first, m[0].last), (first, date(2024, 10, 31)));
        assert_eq!((m[2].first, m[2].last), (date(2024, 12, 1), date(2024, 12, 31)));
        assert_eq!((m[3].first, m[3].last), (date(2025, 1, 1), date(2025, 1, 31)));
        assert_eq!((m[4].first, m[4].last), (date(2025, 2, 1), date(2025, 2, 28)));
        assert_eq!((m[26].first, m[26].last), (date(2026, 12, 1), today));
        assert_eq!(m[26].to, n - 1);
        assert_eq!(bucket_label(&m[25], Unit::Month, false), "Nov 2026");
        assert_eq!(bucket_label(&m[26], Unit::Month, true), "Dec 2026 · so far");

        let q = buckets(first, n, Unit::Quarter);
        assert_eq!(q.len(), 9);
        assert_eq!((q[0].first, q[0].last), (first, date(2024, 12, 31)));
        assert_eq!((q[1].first, q[1].last), (date(2025, 1, 1), date(2025, 3, 31)));
        assert_eq!((q[4].first, q[4].last), (date(2025, 10, 1), date(2025, 12, 31)));
        assert_eq!((q[8].first, q[8].last), (date(2026, 10, 1), today));
        assert_eq!(bucket_label(&q[4], Unit::Quarter, false), "Q4 2025");
        assert_eq!(bucket_label(&q[8], Unit::Quarter, true), "Q4 2026 · so far");
        assert_eq!(bucket_label(&q[1], Unit::Quarter, false), "Q1 2025");
        // Days: Wed, Nov 12 (and no "so far").
        let d = buckets(date(2025, 11, 12), 1, Unit::Day)[0];
        assert_eq!(bucket_label(&d, Unit::Day, true), "Wed, Nov 12");
    }

    #[test]
    fn a_point_is_the_total_of_its_days() {
        let today = date(2026, 12, 2);
        // 2 years: per month, 1M a day.
        let c = chart(&history(today, 820, 1_000_000), 1, None, SIZE, Range::AllTime);
        assert_eq!(c.unit, Unit::Month);
        assert_eq!(c.days.len(), 28);
        // November: 30 days; this December so far: 2 days.
        let nov = &c.days[c.days.len() - 2];
        assert_eq!((nov.date.as_str(), nov.points[0].1.as_str()), ("Nov 2026", "30M"));
        let dec = &c.days[c.days.len() - 1];
        assert_eq!((dec.date.as_str(), dec.points[0].1.as_str()), ("Dec 2026 · so far", "2M"));
        assert_eq!(c.y_max, "31M");
        assert_eq!(c.year, "2024–2026");
        assert_eq!(c.label(None), "Tokens per month by model");
        // The same days as Last 30 days: per day.
        let c = chart(&history(today, 30, 1_000_000), 1, None, SIZE, Range::Last30Days);
        assert_eq!((c.unit, c.days.len(), c.y_max.as_str()), (Unit::Day, 30, "1M"));
        assert_eq!(c.days[29].date, "Wed, Dec 2");
        assert_eq!(c.year, "2026");
        // Last 7 days across New Year.
        let c = chart(&history(date(2027, 1, 3), 7, 5), 1, None, SIZE, Range::Last7Days);
        assert_eq!(c.year, "2026–2027");
    }

    #[test]
    fn day_labels_start_and_end_with_the_line() {
        // Standard: 280 wide.
        let width = 280.0;
        for days in [7i64, 30, 31, 61, 90] {
            let c = chart(&history(date(2026, 12, 2), days, 9), 1, None, (width, 96.0), Range::AllTime);
            assert_eq!(c.ticks.len(), 4, "{days} days");
            let first = &c.ticks[0];
            let last = &c.ticks[3];
            assert_eq!((first.align, first.x, first.left), (Align::Left, PLOT_X, PLOT_X));
            assert_eq!((last.align, last.x), (Align::Right, width));
            assert!((last.left + last.width - width).abs() < 0.01);
            assert_eq!(last.label, "Dec 2");
            assert!(c.ticks[1..3].iter().all(|t| t.align == Align::Centre));
            assert!(c.marks.is_empty());
            inside_the_line(&c, width);
        }
        // Last 7 days: Nov 26, Nov 28, Nov 30, Dec 2.
        let c = chart(&history(date(2026, 12, 2), 7, 9), 1, None, (width, 96.0), Range::Last7Days);
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Nov 26", "Nov 28", "Nov 30", "Dec 2"]);
        // Two days: both, at the ends.
        let c = chart(&history(date(2026, 12, 2), 2, 9), 1, None, (width, 96.0), Range::AllTime);
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Dec 1", "Dec 2"]);
        // Three days in a narrow chart: the middle one would touch the
        // last, which always shows.
        let c = chart(&history(date(2026, 12, 2), 3, 9), 1, None, (120.0, 96.0), Range::AllTime);
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Nov 30", "Dec 2"]);
        inside_the_line(&c, 120.0);
    }

    #[test]
    fn week_labels_are_months() {
        // 9 months up to Dec 2, 2026 (Mar 5 on): per week, a month name
        // where a week ends in a new month, Mar to Dec. Four weeks apart is
        // too close for "May" and 14 px: every other month (models-ranges.png).
        let width = 280.0;
        let c = chart(&history(date(2026, 12, 2), 273, 9), 1, None, (width, 96.0), Range::AllTime);
        assert_eq!(c.unit, Unit::Week);
        assert_eq!(c.days.len(), 39);
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Mar", "May", "Jul", "Sep", "Nov"]);
        assert!(c.ticks.iter().all(|t| t.align == Align::Centre));
        assert!(c.marks.is_empty());
        inside_the_line(&c, width);
        // The first is moved right to start with the line.
        assert_eq!(c.ticks[0].left, PLOT_X);
        assert_eq!(c.days[38].date, "Nov 26 – Dec 2");
        // A year in a narrow chart: every fourth month, still inside.
        let c = chart(&history(date(2026, 12, 2), 366, 9), 1, None, (150.0, 96.0), Range::AllTime);
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["Dec", "Apr", "Aug", "Dec"]);
        inside_the_line(&c, 150.0);
        assert!((c.ticks[3].left + c.ticks[3].width - 150.0).abs() < 0.01);
    }

    #[test]
    fn year_labels_for_two_and_four_years() {
        let width = 280.0;
        let today = date(2026, 12, 2);
        // 2 years (Sep 2024 on): per month, 2025 and 2026 at their
        // Januaries, centred on them, with a mark each.
        let c = chart(&history(today, 820, 9), 1, None, (width, 96.0), Range::AllTime);
        assert_eq!(c.unit, Unit::Month);
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["2025", "2026"]);
        let jan = |y: i32| c.days.iter().position(|d| d.date == format!("Jan {y}")).unwrap();
        assert_eq!(c.ticks[0].x, c.days[jan(2025)].x);
        assert_eq!(c.ticks[1].x, c.days[jan(2026)].x);
        assert!((c.ticks[0].left + c.ticks[0].width / 2.0 - c.ticks[0].x).abs() < 0.01);
        assert_eq!(c.marks, [c.ticks[0].x, c.ticks[1].x]);
        inside_the_line(&c, width);

        // 4 years (Nov 2022 on): 2023 to 2026; the first moved right to
        // start with the line.
        let c = chart(&history(today, 1490, 9), 1, None, (width, 96.0), Range::AllTime);
        assert_eq!(c.unit, Unit::Month);
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["2023", "2024", "2025", "2026"]);
        assert_eq!(c.marks.len(), 4);
        assert_eq!(c.year, "2022–2026");
        assert_eq!(c.ticks[0].left, PLOT_X);
        inside_the_line(&c, width);
        // Evenly spaced: 12 months apart each.
        let gaps: Vec<f32> = c.ticks.windows(2).map(|w| w[1].x - w[0].x).collect();
        assert!(gaps.windows(2).all(|g| (g[0] - g[1]).abs() < 0.01), "{gaps:?}");

        // 4 years in a narrow chart: every third year, still evenly.
        let c = chart(&history(today, 1490, 9), 1, None, (110.0, 96.0), Range::AllTime);
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["2023", "2026"]);
        assert_eq!(c.marks.len(), 2);
        inside_the_line(&c, 110.0);

        // A January right at the start: moved right to start with the line.
        let c = chart(&history(date(2027, 6, 30), 2 * 365 + 181, 9), 1, None, (width, 96.0), Range::AllTime);
        assert_eq!(c.days[0].date, "Jan 2025");
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["2025", "2026", "2027"]);
        assert_eq!(c.ticks[0].left, PLOT_X);
        assert_eq!(c.marks[0], PLOT_X);
        inside_the_line(&c, width);
    }

    #[test]
    fn quarters_past_five_years() {
        let today = date(2026, 12, 2);
        let c = chart(&history(today, 6 * 365, 9), 1, None, (280.0, 96.0), Range::AllTime);
        assert_eq!(c.unit, Unit::Quarter);
        assert_eq!(c.days.len(), 25);
        assert_eq!(c.days[24].date, "Q4 2026 · so far");
        assert_eq!(c.label(None), "Tokens per quarter by model");
        let labels: Vec<&str> = c.ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, ["2021", "2022", "2023", "2024", "2025", "2026"]);
        assert_eq!(c.marks.len(), 6);
        inside_the_line(&c, 280.0);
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
    fn time_over() {
        let now = Local::now();
        let w = |mins| Some(Window { used_pct: 10.0, resets_at: now + Duration::minutes(mins) });
        let week = Duration::days(7);
        // "Resets in 11h 44m": 93 % of the week.
        assert_eq!(elapsed(w(11 * 60 + 44), week, now).map(|e| (e * 100.0).round()), Some(93.0));
        assert_eq!(elapsed(w(150), Duration::hours(5), now), Some(0.5));
        // A little longer than the period: its start.
        assert_eq!(elapsed(w(301), Duration::hours(5), now), Some(0.0));
        assert_eq!(elapsed(w(-1), week, now), None);
        assert_eq!(elapsed(None, week, now), None);
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn labels(m: &[MonthLabel]) -> Vec<(&str, usize)> {
        m.iter().map(|m| (m.label.as_str(), m.week)).collect()
    }

    /// A snapshot as the store makes it: 15 weeks from `start`, all at level
    /// 1 but the first day.
    fn snapshot(start: NaiveDate, range: Range, page: usize, last_page: usize) -> Snapshot {
        let mut heatmap = [1u8; HEATMAP_DAYS];
        heatmap[0] = 0;
        Snapshot {
            limits: None,
            range,
            stats_range: range,
            models: Vec::new(),
            model_count: 0,
            daily: Vec::new(),
            heatmap,
            heatmap_days: vec![DayTotal { tokens: 5_000_000, sessions: 2 }; HEATMAP_DAYS],
            heatmap_start: start,
            heatmap_page: page,
            heatmap_last_page: last_page,
            stats: Default::default(),
            last_event: None,
        }
    }

    #[test]
    fn heatmap_months_and_future_days() {
        // As in the design: opened Wed Dec 2, 2026; first column Sun Aug 23.
        let (start, today) = (date(2026, 8, 23), date(2026, 12, 2));
        let a = activity(&snapshot(start, Range::AllTime, 0, 4), today, WidgetSize::Standard);
        assert_eq!(a.kind, ActivityKind::Weeks);
        assert_eq!(labels(&a.months), [("Sep", 1), ("Oct", 5), ("Nov", 10), ("Dec", 14)]);
        assert_eq!((a.year.as_str(), a.span.as_str()), ("2026", "Aug 23 – Dec 2"));
        assert_eq!((a.older, a.newer), (true, false));
        assert_eq!(a.days[0].level, Some(0));
        // Last column: Sun Nov 29 – Wed Dec 2 drawn, Thu – Sat not.
        assert_eq!(a.days[14 * 7 + 3].level, Some(1));
        assert_eq!(a.days[14 * 7 + 4].level, None);
        assert_eq!(a.days.iter().filter(|d| d.level.is_none()).count(), 3);
        assert_eq!(a.days[14 * 7 + 3].tip.date, "Wed, Dec 2");

        // Dec 1 not reached yet: no "Dec".
        let m = month_labels(start - Duration::days(7), today - Duration::days(7), 16.0, 12.0);
        assert_eq!(m.last().map(|m| m.label.as_str()), Some("Nov"));
    }

    #[test]
    fn older_pages() {
        // stats-page-2.png: Jan 25 – May 9, 2026, both buttons on.
        let a = activity(&snapshot(date(2026, 1, 25), Range::AllTime, 2, 4), date(2026, 12, 2), WidgetSize::Standard);
        assert_eq!(labels(&a.months), [("Feb", 1), ("Mar", 5), ("Apr", 9), ("May", 13)]);
        assert_eq!((a.year.as_str(), a.span.as_str()), ("2026", "Jan 25 – May 9"));
        assert_eq!((a.older, a.newer), (true, true));
        assert!(a.days.iter().all(|d| d.level.is_some()));
        // stats-page-cross-year.png: Oct 12, 2025 – Jan 24, 2026. October
        // has only one more column: no label for it.
        let a = activity(&snapshot(date(2025, 10, 12), Range::AllTime, 3, 4), date(2026, 12, 2), WidgetSize::Standard);
        assert_eq!(labels(&a.months), [("Nov", 2), ("Dec", 7), ("Jan", 11)]);
        assert_eq!((a.year.as_str(), a.span.as_str()), ("2025–2026", "Oct 12 – Jan 24"));
        // stats-page-oldest.png: starts on the week of Mon Sep 8, 2025;
        // September goes on for 3 columns, so it is named over the first.
        let a = activity(&snapshot(date(2025, 9, 7), Range::AllTime, 4, 4), date(2026, 12, 2), WidgetSize::Compact);
        assert_eq!(labels(&a.months), [("Sep", 0), ("Oct", 3), ("Nov", 7), ("Dec", 12)]);
        assert_eq!((a.span.as_str(), a.older, a.newer), ("Sep 7 – Dec 20", false, true));
        // A month that begins in the first week is named there too.
        let m = month_labels(date(2026, 2, 1), date(2026, 12, 2), 16.0, 12.0);
        assert_eq!(m.first().map(|m| (m.label.as_str(), m.week)), Some(("Feb", 0)));
    }

    #[test]
    fn month_labels_never_touch() {
        // Columns 6 px apart: every label would touch the next. The first
        // and the last stay, the ones in between go.
        let m = month_labels(date(2026, 8, 23), date(2026, 12, 2), 6.0, 4.0);
        assert_eq!(labels(&m), [("Sep", 1), ("Dec", 14)]);
        // Two left, too close: the first stays, the last too (pulled in).
        let m = month_labels(date(2026, 8, 30), date(2026, 12, 2), 3.0, 2.0);
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn month_and_week_views() {
        let start = date(2026, 8, 23);
        let today = date(2026, 12, 2);
        // stats-range-30.png: Nov 3 (a Tuesday) – Dec 2.
        let a = activity(&snapshot(start, Range::Last30Days, 0, 4), today, WidgetSize::Standard);
        assert_eq!(a.kind, ActivityKind::Month);
        assert_eq!((a.days.len(), a.lead), (30, 2));
        assert_eq!((a.days[0].date, a.days[29].date), (date(2026, 11, 3), today));
        assert_eq!((a.year.as_str(), a.span.as_str()), ("2026", "Nov 3 – Dec 2"));
        assert!(a.months.is_empty() && !a.older && !a.newer);
        // stats-range-7.png: Thu Nov 26 – Wed Dec 2.
        let a = activity(&snapshot(start, Range::Last7Days, 0, 4), today, WidgetSize::Standard);
        assert_eq!(a.kind, ActivityKind::Week);
        assert_eq!(a.days.len(), 7);
        assert_eq!(a.days[0].tip.date, "Thu, Nov 26");
        assert_eq!(a.span, "Nov 26 – Dec 2");
        // Across New Year.
        let a = activity(&snapshot(date(2026, 9, 27), Range::Last30Days, 0, 0), date(2027, 1, 5), WidgetSize::Compact);
        assert_eq!((a.year.as_str(), a.span.as_str()), ("2026–2027", "Dec 7 – Jan 5"));
    }
}
