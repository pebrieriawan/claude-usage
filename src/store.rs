//! `UsageStore`: the daily usage summary and the `Snapshot` the UI shows.
//!
//! Events from the JSONL reader are folded into a summary per local day:
//! tokens per model and the time span of each session. Every number in the
//! `Snapshot` is per day, so nothing is lost. The same summary is saved to
//! `cache.json` (see `crate::cache`) and merged back on the next start, so
//! totals survive when Claude Code deletes old JSONL files.

use crate::collector::jsonl::{Usage, UsageEvent};
use crate::collector::limits::Limits;
use crate::format;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Weeks shown in the Activity heatmap.
pub const HEATMAP_WEEKS: usize = 15;
pub const HEATMAP_DAYS: usize = HEATMAP_WEEKS * 7;
/// Rows in the Models list.
pub const TOP_MODELS: usize = 3;

/// Time range of the Models card or of the Stats tab: each has
/// its own.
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

    /// Command-line form: `7d`, `30d` or `all`.
    pub fn from_arg(s: &str) -> Option<Range> {
        match s.trim().to_ascii_lowercase().as_str() {
            "7d" => Some(Range::Last7Days),
            "30d" => Some(Range::Last30Days),
            "all" => Some(Range::AllTime),
            _ => None,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Tokens {
    #[serde(default)]
    pub input: u64,
    #[serde(default)]
    pub output: u64,
    #[serde(default)]
    pub cache_read: u64,
    #[serde(default)]
    pub cache_write: u64,
    /// Tokens known only as a total, without the split above: days imported
    /// from Claude Code's `stats-cache.json` (`collector::stats_cache`).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unsplit: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write + self.unsplit
    }

    fn add(&mut self, o: &Tokens) {
        self.input += o.input;
        self.output += o.output;
        self.cache_read += o.cache_read;
        self.cache_write += o.cache_write;
        self.unsplit += o.unsplit;
    }

    fn add_usage(&mut self, u: &Usage) {
        self.input += u.input;
        self.output += u.output;
        self.cache_read += u.cache_read;
        self.cache_write += u.cache_write;
    }
}

/// First and last event of one session on one day, Unix milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub first: i64,
    pub last: i64,
}

impl Span {
    fn at(ms: i64) -> Span {
        Span {
            first: ms,
            last: ms,
        }
    }

    fn widen(&mut self, o: Span) {
        self.first = self.first.min(o.first);
        self.last = self.last.max(o.last);
    }
}

/// Activity on one local calendar day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    /// Tokens per model id.
    #[serde(default)]
    pub models: BTreeMap<String, Tokens>,
    /// Message lines (`user`, `assistant`, `attachment`, `system`), as `/stats`
    /// counts them. Picks the most active day.
    #[serde(default)]
    pub messages: u64,
    /// Span per `sessionId`, from every timestamped line. Lines without a
    /// `sessionId` still count for tokens, messages and active days.
    #[serde(default)]
    pub sessions: BTreeMap<String, Span>,
    /// Number of sessions according to `stats-cache.json`, for days known only
    /// from there (no ids, so it counts for that day alone).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_count: Option<u64>,
}

impl Day {
    pub fn total(&self) -> u64 {
        self.models.values().map(Tokens::total).sum()
    }

    /// Model (`format::base_id`) and tokens wherever the full split is known
    /// (not a total imported from `stats-cache.json`). The Models section uses
    /// only these. A model may come more than once, under ids with and without
    /// a date.
    fn split_tokens(&self) -> impl Iterator<Item = (&str, &Tokens)> {
        self.models
            .iter()
            .filter(|(_, t)| t.unsplit == 0)
            .map(|(id, t)| (format::base_id(id), t))
    }

    /// Sessions on this day: from the JSONL, else the count in
    /// `stats-cache.json`. 0 if neither knows.
    fn sessions_shown(&self) -> u64 {
        match self.sessions.keys().filter(|id| !id.is_empty()).count() {
            0 => self.session_count.unwrap_or(0),
            n => n as u64,
        }
    }

    /// Known only from `stats-cache.json`: no line of it was ever read.
    fn is_imported(&self) -> bool {
        self.messages == 0 && self.sessions.is_empty()
    }

    fn add_event(&mut self, e: &UsageEvent) {
        if let Some(u) = &e.usage {
            self.models.entry(u.model.clone()).or_default().add_usage(u);
        }
        if e.message {
            self.messages += 1;
        }
        if e.session_id.is_empty() {
            return;
        }
        let at = Span::at(e.ts.timestamp_millis());
        self.sessions
            .entry(e.session_id.clone())
            .and_modify(|s| s.widen(at))
            .or_insert(at);
    }
}

/// Daily summary, keyed by local date.
pub type Days = BTreeMap<NaiveDate, Day>;

/// Combines one day of the saved summary with the same day read from JSONL now.
///
/// Each side can only miss data, never add any: the cache misses what came
/// after it was saved, the JSONL misses files Claude Code has deleted. So per
/// model the larger total is right (a tie keeps `live`), so is the larger
/// message count, and session spans are joined.
pub fn merge_day(archive: Option<&Day>, live: &Day) -> Day {
    let mut out = archive.cloned().unwrap_or_default();
    out.messages = out.messages.max(live.messages);
    for (model, t) in &live.models {
        let e = out.models.entry(model.clone()).or_default();
        if t.total() >= e.total() {
            *e = *t;
        }
    }
    for (id, s) in &live.sessions {
        out.sessions
            .entry(id.clone())
            .and_modify(|x| x.widen(*s))
            .or_insert(*s);
    }
    out
}

/// `merge_day` for every day of both summaries.
pub fn merge(archive: &Days, live: &Days) -> Days {
    let mut out = archive.clone();
    for (date, day) in live {
        let merged = merge_day(archive.get(date), day);
        out.insert(*date, merged);
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelRow {
    /// Model id without a date (`format::base_id`), e.g. `claude-opus-5-5`.
    pub model: String,
    /// Display name, e.g. `Opus 5.5`.
    pub name: String,
    pub tokens: Tokens,
    /// Share of all tokens with a full split in the range, 0–1 (counted over
    /// every model).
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
    /// Model (`format::base_id`) with the most tokens, imported totals included.
    pub favorite_model: Option<String>,
    pub tokens: Tokens,
    /// Unique `sessionId`s with any line in the range.
    pub sessions: usize,
    /// Days with at least one line.
    pub active_days: u32,
    /// Length of the range in days (7 or 30); for All time, days from the
    /// first event up to today (inclusive).
    pub span_days: u32,
    /// Day with the most messages (as `/stats`), and its message count.
    /// `None` if no day in the range has messages.
    pub most_active_day: Option<(NaiveDate, u64)>,
    /// Time between the first and last line of the longest session inside
    /// the range, seconds.
    pub longest_session_secs: i64,
    pub longest_streak: u32,
    /// Streak that ends today or yesterday, else 0.
    pub current_streak: u32,
}

/// What one day of the heatmap adds up to, every source included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DayTotal {
    pub tokens: u64,
    /// 0 if not known.
    pub sessions: u64,
}

/// What a snapshot is for: the Models card's range, the Stats tab's, and
/// the page of the All time calendar (0 = the newest 15 weeks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Choice {
    pub models: Range,
    pub stats: Range,
    pub page: usize,
}

impl Choice {
    /// The same range for both, newest page.
    pub fn both(range: Range) -> Choice {
        Choice { models: range, stats: range, page: 0 }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// `None` until the status line bridge has written limits ("Waiting for Claude Code…").
    pub limits: Option<Limits>,
    /// The Models card's range.
    pub range: Range,
    /// The Stats tab's range: the Activity card and the overview.
    pub stats_range: Range,
    /// Top 3 models by share in the range. Like `model_count` and `daily`,
    /// only from tokens with a full split; `heatmap` and `stats` use
    /// everything.
    pub models: Vec<ModelRow>,
    /// Number of models used in the range (the list shows at most 3).
    pub model_count: usize,
    /// One point per day of the range, oldest first, for the line chart. All
    /// time starts at the oldest day with a full split.
    pub daily: Vec<DayPoint>,
    /// 15 weeks × 7 days of the page `heatmap_page`, index `week * 7 +
    /// weekday` (week 0 = oldest, weekday 0 = Sunday). Level 0–4, a quarter
    /// of the busiest day of these 15 weeks. Days after today are 0. Last 30
    /// and Last 7 days show the end of the newest page, with its levels.
    pub heatmap: [u8; HEATMAP_DAYS],
    /// The days behind `heatmap`, same index.
    pub heatmap_days: Vec<DayTotal>,
    /// Date of `heatmap[0]` (a Sunday).
    pub heatmap_start: NaiveDate,
    /// Page shown (0 = newest; the one asked for, at most the oldest) and the
    /// oldest page. The oldest page starts on the week of the first data.
    pub heatmap_page: usize,
    pub heatmap_last_page: usize,
    /// The overview, over `stats_range`.
    pub stats: Stats,
    /// Time of the newest line (with a `sessionId`) in the history, if any.
    pub last_event: Option<DateTime<Local>>,
}

/// Usage seen so far: what the JSONL holds now (`live`), what `cache.json`
/// remembered (`archive`), and both merged (`days`), which every number uses.
#[derive(Debug, Default)]
pub struct UsageStore {
    live: Days,
    archive: Days,
    days: Days,
    events: usize,
}

impl UsageStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds events (already de-duplicated by the reader). Returns `true` if any were added.
    pub fn add(&mut self, events: impl IntoIterator<Item = UsageEvent>) -> bool {
        let mut touched = BTreeSet::new();
        for e in events {
            let date = e.ts.date_naive();
            self.live.entry(date).or_default().add_event(&e);
            touched.insert(date);
            self.events += 1;
        }
        for date in &touched {
            let merged = merge_day(self.archive.get(date), &self.live[date]);
            self.days.insert(*date, merged);
        }
        !touched.is_empty()
    }

    /// Sets the summary loaded from `cache.json`.
    pub fn set_archive(&mut self, archive: Days) {
        self.archive = archive;
        self.days = merge(&self.archive, &self.live);
    }

    /// Adds days from Claude Code's `stats-cache.json` that neither the JSONL
    /// nor `cache.json` know (call after both are in). They join the archive,
    /// so `cache.json` keeps them. Days imported before get their number of
    /// sessions if it was missing. Returns how many days were added.
    pub fn import_missing(&mut self, days: Days) -> usize {
        let mut added = 0;
        for (date, day) in days {
            if let Some(known) = self.days.get_mut(&date) {
                if known.is_imported() && known.session_count.is_none() {
                    known.session_count = day.session_count;
                    if let Some(a) = self.archive.get_mut(&date) {
                        a.session_count = day.session_count;
                    }
                }
                continue;
            }
            if day.models.is_empty() {
                continue;
            }
            self.archive.insert(date, day.clone());
            self.days.insert(date, day);
            added += 1;
        }
        added
    }

    /// The merged daily summary (what `cache.json` should hold next).
    pub fn days(&self) -> &Days {
        &self.days
    }

    /// Every model id, in order of first use (for `colors::Palette`).
    pub fn model_ids(&self) -> Vec<&str> {
        let mut ids: Vec<&str> = Vec::new();
        for day in self.days.values() {
            for id in day.models.keys() {
                if !ids.contains(&id.as_str()) {
                    ids.push(id);
                }
            }
        }
        ids
    }

    /// Number of timestamped lines added from the JSONL.
    pub fn event_count(&self) -> usize {
        self.events
    }

    /// Days known only from the cache (their JSONL files are gone).
    pub fn cache_only_days(&self) -> usize {
        self.archive
            .keys()
            .filter(|d| !self.live.contains_key(d))
            .count()
    }

    /// Tokens per model in `range`, largest first (for checks against `/stats`).
    pub fn totals_by_model(&self, range: Range, today: NaiveDate) -> Vec<(String, Tokens)> {
        let mut v: Vec<(String, Tokens)> = per_model(&self.in_range(range, today))
            .into_iter()
            .map(|(m, t)| (m.to_string(), t))
            .collect();
        v.sort_by(|a, b| b.1.total().cmp(&a.1.total()).then_with(|| a.0.cmp(&b.0)));
        v
    }

    /// Builds everything the UI needs for `range` (Models and Stats alike,
    /// newest page), as of `now`.
    pub fn snapshot(&self, limits: Option<Limits>, range: Range, now: DateTime<Local>) -> Snapshot {
        self.snapshot_for(limits, Choice::both(range), now)
    }

    /// Builds everything the UI needs for `choice`, as of `now`.
    pub fn snapshot_for(&self, limits: Option<Limits>, choice: Choice, now: DateTime<Local>) -> Snapshot {
        let today = now.date_naive();
        let range = choice.models;
        let in_range = self.in_range(range, today);

        let (models, model_count) = model_rows(&in_range);
        let daily = daily_points(&in_range, &models, range.start(today), today);
        // Pages only in All time; the other two show the newest weeks.
        let page = if choice.stats == Range::AllTime { choice.page } else { 0 };
        let last_page = last_page(&self.days, today);
        let page = page.min(last_page);
        let (heatmap, heatmap_days, heatmap_start) = heatmap(&self.days, page_start(&self.days, today, page), today);
        let stats_days = self.in_range(choice.stats, today);
        let stats = stats(&stats_days, choice.stats.start(today), today);
        let last_event = self
            .days
            .values()
            .flat_map(|d| d.sessions.values())
            .map(|s| s.last)
            .max()
            .and_then(|ms| Local.timestamp_millis_opt(ms).single());

        Snapshot {
            limits,
            range,
            stats_range: choice.stats,
            models,
            model_count,
            daily,
            heatmap,
            heatmap_days,
            heatmap_start,
            heatmap_page: page,
            heatmap_last_page: last_page,
            stats,
            last_event,
        }
    }

    /// Days from the range start on (days after today included, as events
    /// with a clock ahead of ours still count).
    fn in_range(&self, range: Range, today: NaiveDate) -> Vec<(NaiveDate, &Day)> {
        let start = range.start(today).unwrap_or(NaiveDate::MIN);
        self.days.range(start..).map(|(d, day)| (*d, day)).collect()
    }
}

/// Tokens per model id as written (ids with a date on their own), as `/stats`.
fn per_model<'a>(days: &[(NaiveDate, &'a Day)]) -> HashMap<&'a str, Tokens> {
    let mut map: HashMap<&str, Tokens> = HashMap::new();
    for (_, day) in days {
        for (model, t) in &day.models {
            map.entry(model.as_str()).or_default().add(t);
        }
    }
    map
}

/// Top models by tokens with a full split; shares are counted over every
/// model.
fn model_rows(days: &[(NaiveDate, &Day)]) -> (Vec<ModelRow>, usize) {
    let mut per_model: HashMap<&str, Tokens> = HashMap::new();
    for (_, day) in days {
        for (model, t) in day.split_tokens() {
            per_model.entry(model).or_default().add(t);
        }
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
    days: &[(NaiveDate, &Day)],
    models: &[ModelRow],
    start: Option<NaiveDate>,
    today: NaiveDate,
) -> Vec<DayPoint> {
    let oldest = || {
        days.iter()
            .find(|(_, day)| day.split_tokens().next().is_some())
            .map(|(d, _)| *d)
    };
    let Some(first) = start.or_else(oldest) else {
        return Vec::new();
    };
    let by_date: HashMap<NaiveDate, &Day> = days.iter().copied().collect();
    first
        .iter_days()
        .take_while(|d| *d <= today)
        .map(|date| DayPoint {
            date,
            tokens: models
                .iter()
                .map(|m| {
                    by_date
                        .get(&date)
                        .into_iter()
                        .flat_map(|day| day.split_tokens())
                        .filter(|(model, _)| *model == m.model)
                        .map(|(_, t)| t.total())
                        .sum()
                })
                .collect(),
        })
        .collect()
}

/// The Sunday on or before `d`.
fn sunday_of(d: NaiveDate) -> NaiveDate {
    d - Duration::days(d.weekday().num_days_from_sunday() as i64)
}

/// Days from the oldest page's first Sunday (the week of the first data) to
/// the newest page's; 0 when the history fits on one page.
fn oldest_offset(days: &Days, today: NaiveDate) -> i64 {
    let newest = sunday_of(today) - Duration::weeks(HEATMAP_WEEKS as i64 - 1);
    days.keys()
        .next()
        .map_or(0, |first| (newest - sunday_of(*first)).num_days().max(0))
}

/// The oldest page of the All time calendar (0: only one).
fn last_page(days: &Days, today: NaiveDate) -> usize {
    (oldest_offset(days, today) as usize).div_ceil(HEATMAP_DAYS)
}

/// First Sunday of `page`: 15 weeks back per page, the oldest page starting
/// on the week of the first data (it may show again a few weeks of the page
/// after it).
fn page_start(days: &Days, today: NaiveDate, page: usize) -> NaiveDate {
    let newest = sunday_of(today) - Duration::weeks(HEATMAP_WEEKS as i64 - 1);
    newest - Duration::days((page as i64 * HEATMAP_DAYS as i64).min(oldest_offset(days, today)))
}

/// Level 0 = no tokens; 1–4 = quarter of the busiest day in the 15 weeks
/// from `start`.
fn heatmap(days: &Days, start: NaiveDate, today: NaiveDate) -> ([u8; HEATMAP_DAYS], Vec<DayTotal>, NaiveDate) {
    let mut totals = vec![DayTotal::default(); HEATMAP_DAYS];
    for (d, day) in days.range(start..=today) {
        let idx = (*d - start).num_days() as usize;
        if idx < HEATMAP_DAYS {
            totals[idx] = DayTotal {
                tokens: day.total(),
                sessions: day.sessions_shown(),
            };
        }
    }
    let max = totals.iter().map(|t| t.tokens).max().unwrap_or(0);
    let mut levels = [0u8; HEATMAP_DAYS];
    if max > 0 {
        for (level, t) in levels.iter_mut().zip(totals.iter().map(|t| t.tokens)) {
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
    (levels, totals, start)
}

fn stats(
    days: &[(NaiveDate, &Day)],
    start: Option<NaiveDate>,
    today: NaiveDate,
) -> Stats {
    let Some(&(first_day, _)) = days.first() else {
        return Stats::default();
    };
    let mut tokens = Tokens::default();
    let mut sessions: HashMap<&str, Span> = HashMap::new();
    for (_, day) in days {
        for t in day.models.values() {
            tokens.add(t);
        }
        for (id, s) in &day.sessions {
            if !id.is_empty() {
                sessions
                    .entry(id.as_str())
                    .and_modify(|x| x.widen(*s))
                    .or_insert(*s);
            }
        }
    }

    // As `/stats`: "19 / 30" for a range, first day to today for All time.
    let span_days = ((today - start.unwrap_or(first_day)).num_days() + 1).max(1) as u32;
    // Most messages, as `/stats`. Ties go to the most recent day. Days
    // without messages (imported from stats-cache) never count.
    let most_active_day = days
        .iter()
        .map(|(d, day)| (*d, day.messages))
        .filter(|(_, n)| *n > 0)
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let longest_session_secs = sessions
        .values()
        .map(|s| (s.last - s.first) / 1000)
        .max()
        .unwrap_or(0);
    let active: BTreeSet<NaiveDate> = days.iter().map(|(d, _)| *d).collect();
    let (longest_streak, current_streak) = streaks(&active, today);
    let mut totals: HashMap<&str, u64> = HashMap::new();
    for (id, t) in per_model(days) {
        *totals.entry(format::base_id(id)).or_default() += t.total();
    }
    let favorite_model = totals
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(model, _)| model.to_string());

    Stats {
        favorite_model,
        tokens,
        sessions: sessions.len(),
        active_days: active.len() as u32,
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
