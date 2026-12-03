//! `UsageStore`: holds every usage event and builds the `Snapshot` the UI shows.

use crate::collector::jsonl::UsageEvent;
use crate::collector::limits::Limits;
use crate::format;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Weeks shown in the Activity heatmap.
pub const HEATMAP_WEEKS: usize = 15;
pub const HEATMAP_DAYS: usize = HEATMAP_WEEKS * 7;
/// Rows in the Models list.
pub const TOP_MODELS: usize = 3;

/// Time range shared by Models and Stats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Range {
    #[default]
    AllTime,
    Last30Days,
    Last7Days,
}

impl Range {
    pub fn label(self) -> &'static str {
        match self {
            Range::AllTime => "All time",
            Range::Last30Days => "Last 30 days",
            Range::Last7Days => "Last 7 days",
        }
    }

    /// Next range when the range button is clicked.
    pub fn next(self) -> Range {
        match self {
            Range::AllTime => Range::Last30Days,
            Range::Last30Days => Range::Last7Days,
            Range::Last7Days => Range::AllTime,
        }
    }

    /// First day included, or `None` for all time. `today` is included.
    pub fn start(self, today: NaiveDate) -> Option<NaiveDate> {
        match self {
            Range::AllTime => None,
            Range::Last30Days => Some(today - Duration::days(29)),
            Range::Last7Days => Some(today - Duration::days(6)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    fn add(&mut self, e: &UsageEvent) {
        self.input += e.input;
        self.output += e.output;
        self.cache_read += e.cache_read;
        self.cache_write += e.cache_write;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelRow {
    /// Model id from the JSONL, e.g. `claude-opus-5-5`.
    pub model: String,
    /// Display name, e.g. `Opus 5.5`.
    pub name: String,
    pub tokens: Tokens,
    /// Share of all tokens in the range, 0–1 (counted over every model).
    pub share: f64,
}

/// Tokens on one day, one value per row of `Snapshot::models` (same order).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayPoint {
    pub date: NaiveDate,
    pub tokens: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stats {
    /// Display name of the model with the most tokens.
    pub favorite_model: Option<String>,
    pub tokens: Tokens,
    /// Unique `sessionId`s.
    pub sessions: usize,
    /// Days with at least one event.
    pub active_days: u32,
    /// Days from the first event in the range up to today (inclusive).
    pub span_days: u32,
    /// Day with the most tokens, and its token count.
    pub most_active_day: Option<(NaiveDate, u64)>,
    /// Time between the first and last event of the longest session, seconds.
    pub longest_session_secs: i64,
    pub longest_streak: u32,
    /// Streak that ends today or yesterday, else 0.
    pub current_streak: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// `None` until the status line bridge has written limits ("Waiting for Claude Code…").
    pub limits: Option<Limits>,
    pub range: Range,
    /// Top 3 models by share in the range.
    pub models: Vec<ModelRow>,
    /// Number of models used in the range (the list shows at most 3).
    pub model_count: usize,
    /// One point per day of the range, oldest first, for the line chart.
    pub daily: Vec<DayPoint>,
    /// 15 weeks × 7 days, index `week * 7 + weekday` (week 0 = oldest,
    /// weekday 0 = Sunday). Level 0–4. Days after today are 0.
    pub heatmap: [u8; HEATMAP_DAYS],
    /// Date of `heatmap[0]` (a Sunday).
    pub heatmap_start: NaiveDate,
    pub stats: Stats,
    /// Time of the newest usage event, if any.
    pub last_event: Option<DateTime<Local>>,
}

/// All usage events seen so far.
#[derive(Debug, Default)]
pub struct UsageStore {
    events: Vec<UsageEvent>,
}

impl UsageStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds events (already de-duplicated by the reader). Returns `true` if any were added.
    pub fn add(&mut self, events: impl IntoIterator<Item = UsageEvent>) -> bool {
        let before = self.events.len();
        self.events.extend(events);
        self.events.len() != before
    }

    pub fn events(&self) -> &[UsageEvent] {
        &self.events
    }

    /// Total tokens per model over all time, largest first (for checks against `/stats`).
    pub fn totals_by_model(&self) -> Vec<(String, Tokens)> {
        let mut map: HashMap<&str, Tokens> = HashMap::new();
        for e in &self.events {
            map.entry(e.model.as_str()).or_default().add(e);
        }
        let mut v: Vec<(String, Tokens)> =
            map.into_iter().map(|(m, t)| (m.to_string(), t)).collect();
        v.sort_by(|a, b| b.1.total().cmp(&a.1.total()).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// Builds everything the UI needs for `range`, as of `now`.
    pub fn snapshot(&self, limits: Option<Limits>, range: Range, now: DateTime<Local>) -> Snapshot {
        let today = now.date_naive();
        let start = range.start(today);
        let in_range: Vec<&UsageEvent> = self
            .events
            .iter()
            .filter(|e| start.is_none_or(|s| e.ts.date_naive() >= s))
            .collect();

        let (models, model_count) = model_rows(&in_range);
        let daily = daily_points(&in_range, &models, start, today);
        let (heatmap, heatmap_start) = heatmap(&self.events, today);
        let stats = stats(&in_range, &models, today);
        let last_event = self.events.iter().map(|e| e.ts).max();

        Snapshot {
            limits,
            range,
            models,
            model_count,
            daily,
            heatmap,
            heatmap_start,
            stats,
            last_event,
        }
    }
}

/// Top models by tokens; shares are counted over every model.
fn model_rows(events: &[&UsageEvent]) -> (Vec<ModelRow>, usize) {
    let mut per_model: HashMap<&str, Tokens> = HashMap::new();
    for e in events {
        per_model.entry(e.model.as_str()).or_default().add(e);
    }
    let grand: u64 = per_model.values().map(Tokens::total).sum();
    let count = per_model.len();
    let mut rows: Vec<ModelRow> = per_model
        .into_iter()
        .map(|(model, tokens)| ModelRow {
            model: model.to_string(),
            name: format::model_name(model),
            tokens,
            share: if grand == 0 {
                0.0
            } else {
                tokens.total() as f64 / grand as f64
            },
        })
        .collect();
    rows.sort_by(|a, b| {
        b.tokens
            .total()
            .cmp(&a.tokens.total())
            .then_with(|| a.model.cmp(&b.model))
    });
    rows.truncate(TOP_MODELS);
    (rows, count)
}

fn daily_points(
    events: &[&UsageEvent],
    models: &[ModelRow],
    start: Option<NaiveDate>,
    today: NaiveDate,
) -> Vec<DayPoint> {
    let Some(first) = start.or_else(|| events.iter().map(|e| e.ts.date_naive()).min()) else {
        return Vec::new();
    };
    let index: HashMap<&str, usize> = models
        .iter()
        .enumerate()
        .map(|(i, m)| (m.model.as_str(), i))
        .collect();
    let mut per_day: HashMap<NaiveDate, Vec<u64>> = HashMap::new();
    for e in events {
        if let Some(&i) = index.get(e.model.as_str()) {
            per_day
                .entry(e.ts.date_naive())
                .or_insert_with(|| vec![0; models.len()])[i] += e.total();
        }
    }
    first
        .iter_days()
        .take_while(|d| *d <= today)
        .map(|date| DayPoint {
            date,
            tokens: per_day
                .remove(&date)
                .unwrap_or_else(|| vec![0; models.len()]),
        })
        .collect()
}

/// Level 0 = no tokens; 1–4 = quarter of the busiest day in the 15 weeks.
fn heatmap(events: &[UsageEvent], today: NaiveDate) -> ([u8; HEATMAP_DAYS], NaiveDate) {
    let this_sunday = today - Duration::days(today.weekday().num_days_from_sunday() as i64);
    let start = this_sunday - Duration::weeks(HEATMAP_WEEKS as i64 - 1);

    let mut totals = [0u64; HEATMAP_DAYS];
    for e in events {
        let d = e.ts.date_naive();
        if d < start || d > today {
            continue;
        }
        let idx = (d - start).num_days() as usize;
        if idx < HEATMAP_DAYS {
            totals[idx] += e.total();
        }
    }
    let max = totals.iter().copied().max().unwrap_or(0);
    let mut levels = [0u8; HEATMAP_DAYS];
    if max > 0 {
        for (level, &t) in levels.iter_mut().zip(&totals) {
            *level = if t == 0 {
                0
            } else {
                let r = t as f64 / max as f64;
                if r < 0.25 {
                    1
                } else if r < 0.5 {
                    2
                } else if r < 0.75 {
                    3
                } else {
                    4
                }
            };
        }
    }
    (levels, start)
}

fn stats(events: &[&UsageEvent], models: &[ModelRow], today: NaiveDate) -> Stats {
    if events.is_empty() {
        return Stats::default();
    }
    let mut tokens = Tokens::default();
    let mut per_day: BTreeMap<NaiveDate, u64> = BTreeMap::new();
    let mut sessions: HashMap<&str, (DateTime<Local>, DateTime<Local>)> = HashMap::new();
    for e in events {
        tokens.add(e);
        *per_day.entry(e.ts.date_naive()).or_default() += e.total();
        if !e.session_id.is_empty() {
            let span = sessions
                .entry(e.session_id.as_str())
                .or_insert((e.ts, e.ts));
            span.0 = span.0.min(e.ts);
            span.1 = span.1.max(e.ts);
        }
    }

    let first_day = *per_day.keys().next().unwrap_or(&today);
    let span_days = ((today - first_day).num_days() + 1).max(1) as u32;
    // Ties go to the most recent day.
    let most_active_day = per_day
        .iter()
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| a.0.cmp(b.0)))
        .map(|(d, t)| (*d, *t));
    let longest_session_secs = sessions
        .values()
        .map(|(a, b)| (*b - *a).num_seconds())
        .max()
        .unwrap_or(0);
    let days: BTreeSet<NaiveDate> = per_day.keys().copied().collect();
    let (longest_streak, current_streak) = streaks(&days, today);

    Stats {
        favorite_model: models.first().map(|m| m.name.clone()),
        tokens,
        sessions: sessions.len(),
        active_days: days.len() as u32,
        span_days,
        most_active_day,
        longest_session_secs,
        longest_streak,
        current_streak,
    }
}

/// (longest, current) runs of consecutive active days. The current streak
/// counts only if it ends today or yesterday.
fn streaks(days: &BTreeSet<NaiveDate>, today: NaiveDate) -> (u32, u32) {
    let mut longest = 0;
    let mut run = 0;
    let mut prev: Option<NaiveDate> = None;
    for &d in days {
        run = match prev {
            Some(p) if d - p == Duration::days(1) => run + 1,
            _ => 1,
        };
        longest = longest.max(run);
        prev = Some(d);
    }
    let current = match prev {
        Some(last) if last == today || last == today - Duration::days(1) => run,
        _ => 0,
    };
    (longest, current)
}
