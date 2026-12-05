//! The banner under Models:
//! one at a time, the first of `Kind`s that applies. Red is
//! always plain. The others have a few playful lines each, and a plain one
//! for "Playful messages: Off". Plain data, so it can be tested without a
//! window.

use crate::collector::limits::{Limits, Window};
use crate::format;
use crate::view::Resets;
use chrono::{DateTime, Duration, Local, Timelike};

/// What the banner is about, highest priority first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    LimitReached,
    AlmostReached,
    /// At the pace of the last 30 minutes the session runs out before its reset.
    FastSession,
    /// Much more of the week's limit is used than of the week is over.
    FastWeek,
    GettingHigh,
    JustReset,
    LateNight,
    /// The week resets soon with a lot left.
    LotsLeft,
    /// How to collapse, until the first collapse.
    Tip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Yellow,
    Red,
    Green,
    Blue,
}

impl Kind {
    pub fn tone(self) -> Tone {
        match self {
            Kind::LimitReached | Kind::AlmostReached => Tone::Red,
            Kind::FastSession | Kind::FastWeek | Kind::GettingHigh => Tone::Yellow,
            Kind::JustReset => Tone::Green,
            Kind::LateNight | Kind::LotsLeft | Kind::Tip => Tone::Blue,
        }
    }
}

/// How long the green line after a reset stays.
pub const RESET_SECS: i64 = 8;
/// How long the late-night line stays, once a night.
pub const LATE_NIGHT_SECS: i64 = 60;
/// Claude Code counts as in use for this long after its last line.
const ACTIVE_MINS: i64 = 5;

/// What the choice of the banner depends on.
#[derive(Debug, Clone)]
pub struct Facts {
    pub now: DateTime<Local>,
    pub limits: Option<Limits>,
    /// When the session runs out at its current pace (`Pace`).
    pub runs_out: Option<Duration>,
    /// Limits that have reset in the last `RESET_SECS`.
    pub resets: Resets,
    /// The late-night line is on, or may start now.
    pub late_night: bool,
    /// Set up, and never collapsed so far.
    pub tip: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub kind: Kind,
    /// Playful lines; none: always plain.
    fun: Vec<String>,
    plain: String,
}

impl Notice {
    /// `variant`: a random number that stays the same while the banner shows.
    pub fn text(&self, playful: bool, variant: usize) -> &str {
        if playful && !self.fun.is_empty() {
            &self.fun[variant % self.fun.len()]
        } else {
            &self.plain
        }
    }

    pub fn variants(&self) -> usize {
        self.fun.len()
    }
}

/// Used percentage of a limit that is counting down, else 0.
fn used(w: Option<Window>, now: DateTime<Local>) -> u32 {
    w.filter(|w| !w.is_expired(now)).map_or(0, |w| format::percent(w.used_pct))
}

/// How long the limits run.
pub const WEEK: Duration = Duration::days(7);
pub const SESSION: Duration = Duration::hours(5);

/// When the session runs out, if that is worth a warning: soon, and before
/// its reset. `runs_out`: at its current pace (`Pace`).
pub fn fast_session(w: Option<Window>, runs_out: Option<Duration>, now: DateTime<Local>) -> Option<Duration> {
    let resets_at = w.filter(|w| !w.is_expired(now))?.resets_at;
    runs_out.filter(|t| used(w, now) >= 30 && *t <= Duration::minutes(60) && now + *t < resets_at)
}

/// Much more of the week's limit is used than of the week is over.
pub fn fast_week(w: Option<Window>, now: DateTime<Local>) -> bool {
    let Some(left) = w.filter(|w| !w.is_expired(now)).map(|w| w.resets_at - now) else {
        return false;
    };
    let passed = 100.0 * (1.0 - left.num_seconds() as f64 / WEEK.num_seconds() as f64);
    let week = used(w, now);
    week >= 40 && week as f64 - passed >= 25.0
}

/// "1 day", "5 more hours".
fn count(n: i64, unit: &str) -> String {
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// Time left as "9h" and "9 more hours", below an hour as "45m" and "45 more
/// minutes".
fn hours(left: Duration) -> (String, String) {
    let mins = ((left.num_seconds() + 59) / 60).max(1);
    if mins < 60 {
        (format!("{mins}m"), count(mins, "more minute"))
    } else {
        (format!("{}h", mins / 60), count(mins / 60, "more hour"))
    }
}

/// The banner to show now, if any. `short`: for the Compact widget, which has
/// room for about 34 characters. Both have
/// the same lines in the same order.
pub fn choose(f: &Facts, playful: bool, short: bool) -> Option<Notice> {
    let now = f.now;
    let (five, seven) = f.limits.map_or((None, None), |l| (l.five_hour, l.seven_day));
    let (session, week) = (used(five, now), used(seven, now));
    let left = |w: Option<Window>| w.map_or(Duration::zero(), |w| w.resets_at - now);
    let notice = |kind, fun: Vec<String>, plain: String| Some(Notice { kind, fun, plain });

    // 1. The limit that takes longer to reset is the one to wait for.
    if session == 100 || week == 100 {
        let (name, wait) = if week == 100 && (session < 100 || left(seven) >= left(five)) {
            ("Weekly", left(seven))
        } else {
            ("Session", left(five))
        };
        let secs = (wait.num_milliseconds() + 999) / 1000;
        let what = if short { "hit" } else { "reached" };
        let text = format!("{name} limit {what}, resets in {}", format::countdown(secs));
        return notice(Kind::LimitReached, vec![], text);
    }

    // Limits from 75 % up: the higher one speaks (weekly on a tie), or both.
    let (name, top) = if week >= session { ("Weekly", week) } else { ("Session", session) };
    let both = session >= 75 && week >= 75;
    let rest = 100 - top;
    // 2.
    if top >= 90 {
        let text = match (both, short) {
            (true, false) => "Session & weekly limits almost reached".into(),
            (true, true) => "Both limits almost reached".into(),
            (false, false) => format!("{name} limit almost reached, {rest}% left"),
            (false, true) => format!("{name} limit almost hit, {rest}% left"),
        };
        return notice(Kind::AlmostReached, vec![], text);
    }
    // 3.
    if let Some(t) = fast_session(five, f.runs_out, now) {
        let m = ((t.num_seconds() + 59) / 60).max(1);
        let (fun, plain) = if short {
            (
                vec![
                    format!("Coffee kicked in, ~{m}m left"),
                    format!("Prompts are flying, ~{m}m left"),
                    format!("Speedrun mode, ~{m}m left"),
                    format!("Slow down, cowboy, ~{m}m left"),
                ],
                format!("Session runs out in ~{m}m"),
            )
        } else {
            (
                vec![
                    format!("Coffee kicked in, session ends in ~{m}m"),
                    format!("Prompts are flying, ~{m}m left at this pace"),
                    format!("Speedrun mode, session ends in ~{m}m"),
                    format!("Slow down, cowboy, session ends in ~{m}m"),
                ],
                format!("At this pace the session runs out in ~{m}m"),
            )
        };
        return notice(Kind::FastSession, fun, plain);
    }
    // 4.
    if fast_week(seven, now) {
        let (rest, n) = (100 - week, left(seven).num_days());
        let (days, more) = (count(n, "day"), count(n, "more day"));
        let (fun, plain) = if short {
            (
                vec![
                    format!("{rest}% for {days}, pace yourself"),
                    format!("Big week? {rest}% left, {days} to go"),
                    format!("It's a marathon, {rest}% for {days}"),
                    format!("Week on fast-forward, {rest}% left"),
                ],
                format!("{rest}% weekly left, {days} to go"),
            )
        } else {
            (
                vec![
                    format!("{rest}% left, {days} to go, pace yourself"),
                    format!("Big week already? {rest}% left, {days} to go"),
                    format!("It's a marathon, {rest}% left for {more}"),
                    format!("Weekly budget on fast-forward, {rest}% left"),
                ],
                format!("{rest}% of weekly limit left with {days} to go"),
            )
        };
        return notice(Kind::FastWeek, fun, plain);
    }
    // 5.
    if both {
        let (fun, plain) = if short {
            (
                ["Both limits in sight", "Both limits low, prompt wisely", "Session and week running low"],
                "Session & weekly usage high",
            )
        } else {
            (
                [
                    "Both limits in sight, pick your battles",
                    "Both limits low, time to prompt wisely",
                    "Session and week both running low",
                ],
                "Session & weekly usage are getting high",
            )
        };
        return notice(Kind::GettingHigh, fun.map(String::from).into(), plain.into());
    }
    if top >= 75 {
        let of = if name == "Weekly" { "week" } else { "session" };
        let (fun, plain) = if short {
            (
                vec![
                    format!("{name} limit in sight, {rest}% left"),
                    format!("Prompt wisely, {rest}% of {of} left"),
                    format!("Pick your battles, {rest}% left"),
                ],
                format!("{name} usage high, {rest}% left"),
            )
        } else {
            (
                vec![
                    format!("The limit is in sight, {rest}% of the {of} left"),
                    format!("Time to prompt wisely, {rest}% of the {of} left"),
                    format!("Pick your battles, {rest}% of the {of} left"),
                ],
                format!("{name} usage is getting high, {rest}% left"),
            )
        };
        return notice(Kind::GettingHigh, fun, plain);
    }
    // 6.
    if f.resets.any() {
        let pick = |long: &'static str, brief: &'static str| if short { brief } else { long };
        let (fun, plain) = match (f.resets.session, f.resets.week) {
            (true, true) => (
                [
                    pick("Full reset, the backlog is all yours", "Full reset, backlog is all yours"),
                    pick("Everything reset, full tank again", "Everything reset, full tank"),
                    pick("Fresh session and a brand-new week", "Fresh session, brand-new week"),
                ],
                pick("Session & weekly limits have reset", "Both limits have reset"),
            ),
            (true, false) => (
                [
                    pick("Session reset, the bugs won't fix themselves", "Reset, bugs won't fix themselves"),
                    "Fresh session, go build something",
                    "Fresh session, full tank",
                ],
                "Session limit has reset",
            ),
            _ => (
                ["New week, same bugs, full tank", "New week, clean slate", "Weekly limit reset, full tank"],
                "Weekly limit has reset",
            ),
        };
        return notice(Kind::JustReset, fun.map(String::from).into(), plain.into());
    }
    // 7. Playful only.
    if f.late_night && playful {
        let hour = now.format("%-I %p");
        let fun = if short {
            vec![
                format!("{hour}, the bugs can wait"),
                format!("{hour} commits rarely age well"),
                format!("Night owl mode at {hour}"),
            ]
        } else {
            vec![
                format!("It's {hour}, the bugs can wait till morning"),
                format!("{hour} commits rarely age well"),
                format!("Night owl mode, still going at {hour}"),
            ]
        };
        return notice(Kind::LateNight, fun, String::new());
    }
    // 8.
    if let Some(w) = seven.filter(|w| {
        !w.is_expired(now) && w.resets_at - now < Duration::hours(24) && week <= 50
    }) {
        let rest = 100 - week;
        let (h, more) = hours(w.resets_at - now);
        let (fun, plain) = if short {
            (
                vec![
                    format!("Side project? {rest}% left for {h}"),
                    format!("Use it or lose it, {rest}% for {h}"),
                    format!("{rest}% on the table, resets in {h}"),
                ],
                format!("Resets in {h} with {rest}% left"),
            )
        } else {
            (
                vec![
                    format!("Side project time? {rest}% left, resets in {h}"),
                    format!("Use it or lose it, {rest}% left for {more}"),
                    format!("{rest}% still on the table, resets in {h}"),
                ],
                format!("Week resets in {h} with {rest}% left"),
            )
        };
        return notice(Kind::LotsLeft, fun, plain);
    }
    // 9.
    if f.tip {
        let (fun, plain) = if short {
            (
                [
                    "Double-click empty space to shrink",
                    "Need room? Double-click to shrink",
                    "Psst, double-click to collapse",
                ],
                "Tip: double-click to collapse",
            )
        } else {
            (
                [
                    "Tip: double-click empty space to shrink me",
                    "Need room? Double-click empty space to shrink",
                    "Psst, double-click empty space to collapse",
                ],
                "Tip: double-click empty space to collapse",
            )
        };
        return notice(Kind::Tip, fun.map(String::from).into(), plain.into());
    }
    None
}

/// Claude Code is in use now, between 01:00 and 04:59. `last`: its newest
/// line.
pub fn is_late_night(last: Option<DateTime<Local>>, now: DateTime<Local>) -> bool {
    (1..5).contains(&now.hour())
        && last.is_some_and(|t| (now - t).abs() < Duration::minutes(ACTIVE_MINS) && t.hour() >= 1)
}

/// How fast the session is being used: its percentage over the last 30
/// minutes, from the limits as they came in.
#[derive(Debug, Clone, Default)]
pub struct Pace {
    /// Reset of the session the samples belong to.
    resets_at: Option<DateTime<Local>>,
    /// Oldest first; only changes are kept.
    samples: Vec<(DateTime<Local>, f32)>,
}

impl Pace {
    const SPAN: Duration = Duration::minutes(30);
    /// Less than this says nothing about the pace.
    const LEAST: Duration = Duration::minutes(10);

    /// Takes the limits as they are at `now`.
    pub fn add(&mut self, limits: Option<&Limits>, now: DateTime<Local>) {
        let Some((l, w)) = limits.and_then(|l| Some((l, l.five_hour?))) else {
            *self = Pace::default();
            return;
        };
        // Another session. The same one may move by some seconds.
        if self.resets_at.is_none_or(|t| (t - w.resets_at).abs() > Duration::minutes(10)) {
            self.samples.clear();
        }
        self.resets_at = Some(w.resets_at);
        if self.samples.last().is_none_or(|s| s.1 != w.used_pct) {
            self.samples.push((l.updated_at.min(now), w.used_pct));
        }
        // One sample from before the 30 minutes says where they began.
        let old = self.samples.iter().take_while(|s| s.0 <= now - Self::SPAN).count();
        self.samples.drain(..old.saturating_sub(1));
    }

    /// How long until the session is used up at this pace. `None`: not being
    /// used, or not watched for long enough.
    pub fn runs_out(&self, now: DateTime<Local>) -> Option<Duration> {
        let begun = self.resets_at? - SESSION;
        let used = self.samples.last()?.1;
        let from = now - Self::SPAN;
        let (since, before) = if begun >= from {
            // The session began empty.
            (begun, 0.0)
        } else {
            match self.samples.iter().rev().find(|s| s.0 <= from) {
                Some(s) => (from, s.1),
                None => *self.samples.first()?,
            }
        };
        let (span, more) = (now - since, used - before);
        if span < Self::LEAST || more <= 0.0 {
            return None;
        }
        let secs = span.num_seconds() as f32 * (100.0 - used).max(0.0) / more;
        Some(Duration::seconds(secs as i64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// Tuesday.
    fn at(h: u32, m: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 1, h, m, 0).unwrap()
    }

    fn limits(session: f32, s_mins: i64, week: f32, w_mins: i64) -> Option<Limits> {
        let w = |used_pct, mins| Some(Window { used_pct, resets_at: at(14, 0) + Duration::minutes(mins) });
        Some(Limits {
            five_hour: w(session, s_mins),
            seven_day: w(week, w_mins),
            updated_at: at(14, 0),
        })
    }

    fn facts(limits: Option<Limits>) -> Facts {
        Facts {
            now: at(14, 0),
            limits,
            runs_out: None,
            resets: Resets::default(),
            late_night: false,
            tip: false,
        }
    }

    const DAY: i64 = 24 * 60;

    /// Kind, playful lines and the plain line.
    fn lines(f: &Facts, short: bool) -> Option<(Kind, Vec<String>, String)> {
        let n = choose(f, true, short)?;
        let fun = (0..n.variants()).map(|i| n.text(true, i).to_string()).collect();
        Some((n.kind, fun, n.text(false, 0).to_string()))
    }

    fn kind(f: &Facts) -> Option<Kind> {
        choose(f, true, false).map(|n| n.kind)
    }

    /// The plain line, then the one for Compact.
    fn plain(f: &Facts) -> (String, String) {
        let text = |short| choose(f, false, short).map(|n| n.text(false, 0).to_string()).unwrap_or_default();
        (text(false), text(true))
    }

    fn pair(a: &str, b: &str) -> (String, String) {
        (a.into(), b.into())
    }

    #[test]
    fn red_is_plain() {
        let (kind, fun, _) = lines(&facts(limits(100.0, 42, 45.0, 3 * DAY)), false).unwrap();
        assert_eq!((kind, fun.len()), (Kind::LimitReached, 0));
        for (l, want, brief) in [
            (limits(100.0, 42, 45.0, 3 * DAY), "Session limit reached, resets in 42m", "Session limit hit, resets in 42m"),
            (limits(100.0, 42, 100.0, 28 * 60), "Weekly limit reached, resets in 1d 4h", "Weekly limit hit, resets in 1d 4h"),
            (limits(100.0, 42, 100.0, 10), "Session limit reached, resets in 42m", "Session limit hit, resets in 42m"),
            (limits(10.0, 42, 98.0, DAY), "Weekly limit almost reached, 2% left", "Weekly limit almost hit, 2% left"),
            (limits(91.0, 42, 40.0, DAY), "Session limit almost reached, 9% left", "Session limit almost hit, 9% left"),
            (limits(95.0, 42, 80.0, DAY), "Session & weekly limits almost reached", "Both limits almost reached"),
        ] {
            assert_eq!(plain(&facts(l)), pair(want, brief));
        }
    }

    #[test]
    fn fast_sessions() {
        let mut f = facts(limits(62.0, 180, 45.0, 3 * DAY));
        f.runs_out = Some(Duration::minutes(25));
        let (kind_, fun, text) = lines(&f, false).unwrap();
        assert_eq!(kind_, Kind::FastSession);
        assert_eq!(fun[0], "Coffee kicked in, session ends in ~25m");
        assert_eq!((fun.len(), text.as_str()), (4, "At this pace the session runs out in ~25m"));
        assert_eq!(lines(&f, true).unwrap().1[3], "Slow down, cowboy, ~25m left");
        // Over an hour, after the reset, or hardly used: not shown.
        f.runs_out = Some(Duration::minutes(61));
        assert_eq!(kind(&f), None);
        f.runs_out = Some(Duration::minutes(25));
        f.limits = limits(62.0, 20, 45.0, 3 * DAY);
        assert_eq!(kind(&f), None);
        f.limits = limits(29.0, 180, 45.0, 3 * DAY);
        assert_eq!(kind(&f), None);
        // Before "getting high", after red.
        f.limits = limits(80.0, 180, 45.0, 3 * DAY);
        assert_eq!(kind(&f), Some(Kind::FastSession));
        f.limits = limits(90.0, 180, 45.0, 3 * DAY);
        assert_eq!(kind(&f), Some(Kind::AlmostReached));
    }

    #[test]
    fn fast_weeks() {
        // 5 days left: 28.6 % of the week is over.
        let f = facts(limits(10.0, 60, 60.0, 5 * DAY + 90));
        let (kind_, fun, text) = lines(&f, false).unwrap();
        assert_eq!(kind_, Kind::FastWeek);
        assert_eq!(
            fun,
            [
                "40% left, 5 days to go, pace yourself",
                "Big week already? 40% left, 5 days to go",
                "It's a marathon, 40% left for 5 more days",
                "Weekly budget on fast-forward, 40% left"
            ]
        );
        assert_eq!(text, "40% of weekly limit left with 5 days to go");
        assert_eq!(lines(&f, true).unwrap().1[0], "40% for 5 days, pace yourself");
        // Whole days; one is "1 day".
        let f = facts(limits(10.0, 60, 89.0, 2 * DAY - 10));
        assert_eq!(kind(&f), Some(Kind::GettingHigh), "72 % of the week is over");
        assert_eq!((count(1, "day"), count(1, "more day")), pair("1 day", "1 more day"));
        assert_eq!(kind(&facts(limits(10.0, 60, 53.0, 5 * DAY))), None);
        // 25 points ahead, but below 40 %.
        assert_eq!(kind(&facts(limits(10.0, 60, 39.0, 7 * DAY - 60))), None);
    }

    #[test]
    fn getting_high() {
        let f = facts(limits(10.0, 60, 82.0, DAY));
        let (kind_, fun, _) = lines(&f, false).unwrap();
        assert_eq!(kind_, Kind::GettingHigh);
        assert_eq!(
            fun,
            [
                "The limit is in sight, 18% of the week left",
                "Time to prompt wisely, 18% of the week left",
                "Pick your battles, 18% of the week left"
            ]
        );
        assert_eq!(lines(&f, true).unwrap().1[1], "Prompt wisely, 18% of week left");
        assert_eq!(plain(&f), pair("Weekly usage is getting high, 18% left", "Weekly usage high, 18% left"));
        let f = facts(limits(77.0, 60, 40.0, 3 * DAY));
        assert_eq!(lines(&f, false).unwrap().1[0], "The limit is in sight, 23% of the session left");
        assert_eq!(plain(&f), pair("Session usage is getting high, 23% left", "Session usage high, 23% left"));
        let f = facts(limits(80.0, 60, 76.0, DAY));
        assert_eq!(lines(&f, false).unwrap().1[0], "Both limits in sight, pick your battles");
        assert_eq!(plain(&f), pair("Session & weekly usage are getting high", "Session & weekly usage high"));
        assert_eq!(kind(&facts(limits(74.0, 60, 74.0, DAY))), None);
    }

    #[test]
    fn resets() {
        let mut f = facts(limits(0.0, 300, 45.0, 3 * DAY));
        f.resets.session = true;
        let (kind_, fun, text) = lines(&f, false).unwrap();
        assert_eq!((kind_, fun[0].as_str()), (Kind::JustReset, "Session reset, the bugs won't fix themselves"));
        assert_eq!(text, "Session limit has reset");
        f.resets.week = true;
        assert_eq!(plain(&f), pair("Session & weekly limits have reset", "Both limits have reset"));
        f.resets.session = false;
        assert_eq!(plain(&f), pair("Weekly limit has reset", "Weekly limit has reset"));
        assert_eq!(lines(&f, false).unwrap().1[0], "New week, same bugs, full tank");
        // A warning wins.
        f.limits = limits(80.0, 60, 45.0, 3 * DAY);
        assert_eq!(kind(&f), Some(Kind::GettingHigh));
    }

    #[test]
    fn blue_ones_in_order() {
        let mut f = facts(limits(10.0, 60, 30.0, 9 * 60 + 50));
        f.late_night = true;
        f.tip = true;
        let n = choose(&f, true, false).unwrap();
        assert_eq!((n.kind, n.text(true, 0)), (Kind::LateNight, "It's 2 PM, the bugs can wait till morning"));
        // Never without playful messages.
        assert_eq!(choose(&f, false, false).unwrap().kind, Kind::LotsLeft);
        f.late_night = false;
        assert_eq!(
            lines(&f, false).unwrap().1,
            [
                "Side project time? 70% left, resets in 9h",
                "Use it or lose it, 70% left for 9 more hours",
                "70% still on the table, resets in 9h"
            ]
        );
        assert_eq!(plain(&f), pair("Week resets in 9h with 70% left", "Resets in 9h with 70% left"));
        f.limits = limits(10.0, 60, 50.0, 45);
        assert_eq!(lines(&f, false).unwrap().1[1], "Use it or lose it, 50% left for 45 more minutes");
        assert_eq!(plain(&f).0, "Week resets in 45m with 50% left");
        f.limits = limits(10.0, 60, 50.0, 60);
        assert_eq!(lines(&f, false).unwrap().1[1], "Use it or lose it, 50% left for 1 more hour");
        // Less than half left, or a day to go: only the tip remains.
        for l in [limits(10.0, 60, 51.0, 9 * 60), limits(10.0, 60, 30.0, DAY), None] {
            f.limits = l;
            assert_eq!(kind(&f), Some(Kind::Tip));
        }
        assert_eq!(plain(&f), pair("Tip: double-click empty space to collapse", "Tip: double-click to collapse"));
        f.tip = false;
        assert_eq!(kind(&f), None);
    }

    /// Compact: one line of at most about 34 characters, and as many lines as
    /// the long ones, so a banner keeps its joke when the size changes.
    #[test]
    fn short_lines_fit() {
        let with = |l| facts(l);
        let mut all = vec![
            with(limits(100.0, 42, 45.0, 3 * DAY)),
            with(limits(10.0, 42, 98.0, DAY)),
            with(limits(95.0, 42, 80.0, DAY)),
            with(limits(10.0, 60, 60.0, 5 * DAY)),
            with(limits(10.0, 60, 82.0, DAY)),
            with(limits(80.0, 60, 40.0, DAY)),
            with(limits(80.0, 60, 76.0, DAY)),
            with(limits(10.0, 60, 30.0, 11 * 60)),
        ];
        let mut f = facts(limits(62.0, 180, 45.0, 3 * DAY));
        f.runs_out = Some(Duration::minutes(25));
        all.push(f);
        for (session, week) in [(true, false), (false, true), (true, true)] {
            let mut f = facts(limits(0.0, 300, 45.0, 3 * DAY));
            f.resets = Resets { session, week };
            all.push(f);
        }
        let mut f = facts(None);
        f.tip = true;
        all.push(f.clone());
        f.late_night = true;
        all.push(f);
        for f in &all {
            let (long, short) = (lines(f, false).unwrap(), lines(f, true).unwrap());
            assert_eq!((long.0, long.1.len()), (short.0, short.1.len()));
            for t in short.1.iter().chain([&short.2]) {
                assert!(t.len() <= 35, "{t}: {}", t.len());
            }
            for t in long.1.iter().chain([&long.2]).chain(&short.1).chain([&short.2]) {
                assert!(!t.contains('·'), "{t}");
            }
        }
    }

    #[test]
    fn late_night_hours() {
        let used = |h, m| is_late_night(Some(at(h, m) - Duration::minutes(1)), at(h, m));
        assert!(!used(0, 59) && used(1, 1) && used(4, 59) && !used(5, 0) && !used(14, 0));
        assert!(!is_late_night(Some(at(1, 5)), at(2, 0)), "not in use any more");
        assert!(!is_late_night(None, at(2, 0)));
    }

    #[test]
    fn pace_of_the_last_half_hour() {
        let l = |pct: f32, now: DateTime<Local>| Limits {
            five_hour: Some(Window { used_pct: pct, resets_at: at(17, 0) }),
            seven_day: None,
            updated_at: now,
        };
        let mut p = Pace::default();
        // Not watched long enough.
        p.add(Some(&l(20.0, at(13, 0))), at(13, 0));
        p.add(Some(&l(26.0, at(13, 5))), at(13, 5));
        assert_eq!(p.runs_out(at(13, 5)), None);
        // 12 % in 12 minutes: 68 % left take 68 minutes.
        p.add(Some(&l(32.0, at(13, 12))), at(13, 12));
        assert_eq!(p.runs_out(at(13, 12)).unwrap().num_minutes(), 68);
        // 13:15 to 13:45: from 32 to 62 %.
        p.add(Some(&l(62.0, at(13, 45))), at(13, 45));
        assert_eq!(p.runs_out(at(13, 45)).unwrap().num_minutes(), 38);
        assert!(p.samples.len() <= 2, "{:?}", p.samples);
        // Idle since: the pace falls to nothing.
        assert_eq!(p.runs_out(at(14, 16)), None);
        // Just after the session began: it began empty.
        let mut p = Pace::default();
        p.add(Some(&l(40.0, at(12, 20))), at(12, 20));
        assert_eq!(p.runs_out(at(12, 20)).unwrap().num_minutes(), 30);
        // The next session starts over.
        let next = Limits {
            five_hour: Some(Window { used_pct: 3.0, resets_at: at(22, 0) }),
            ..l(0.0, at(17, 30))
        };
        p.add(Some(&next), at(17, 30));
        assert_eq!(p.samples.len(), 1);
    }
}
