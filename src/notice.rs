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

/// The banner to show now, if any.
pub fn choose(f: &Facts, playful: bool) -> Option<Notice> {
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
        let text = format!("{name} limit reached · resets in {}", format::countdown(secs));
        return notice(Kind::LimitReached, vec![], text);
    }

    // Limits from 75 % up: the higher one speaks (weekly on a tie), or both.
    let (name, top) = if week >= session { ("Weekly", week) } else { ("Session", session) };
    let both = session >= 75 && week >= 75;
    let rest = 100 - top;
    // 2.
    if top >= 90 {
        let text = if both {
            "Session & weekly limits almost reached".into()
        } else {
            format!("{name} limit almost reached · {rest}% left")
        };
        return notice(Kind::AlmostReached, vec![], text);
    }
    // 3.
    if let Some(t) = f.runs_out.filter(|t| {
        session >= 30 && *t <= Duration::minutes(60) && five.is_some_and(|w| now + *t < w.resets_at)
    }) {
        let mins = ((t.num_seconds() + 59) / 60).max(1);
        let fun = ["Speedrun mode", "Easy, turbo", "Hot streak"]
            .map(|s| format!("{s} · session runs out in ~{mins}m"));
        return notice(Kind::FastSession, fun.into(), format!("At this pace the session runs out in ~{mins}m"));
    }
    // 4.
    let passed = 100.0 * (1.0 - left(seven).num_seconds() as f64 / Duration::days(7).num_seconds() as f64);
    if week >= 40 && week as f64 - passed >= 25.0 {
        let day = now.format("%A");
        let fun = vec![
            format!("Payday energy · {week}% of the week used"),
            format!("Weekly budget on fast-forward · {week}% used"),
            format!("{week}% gone by {day} · pace yourself"),
        ];
        return notice(Kind::FastWeek, fun, format!("{week}% of weekly limit used by {day}"));
    }
    // 5.
    if both {
        let fun = vec!["Both limits getting cozy".into(), "Session & week both running low".into()];
        return notice(Kind::GettingHigh, fun, "Session & weekly usage are getting high".into());
    }
    if top >= 75 {
        let fun = vec![
            format!("{name} limit getting cozy · {rest}% left"),
            format!("{name} running a bit low · {rest}% left"),
        ];
        return notice(Kind::GettingHigh, fun, format!("{name} usage is getting high · {rest}% left"));
    }
    // 6.
    if f.resets.any() {
        let (fun, plain) = match (f.resets.session, f.resets.week) {
            (true, true) => (
                ["Everything reset · full tank again", "Fresh session and a brand-new week"],
                "Session & weekly limits have reset",
            ),
            (true, false) => (
                ["Fresh session, full tank", "Session reset · clean slate"],
                "Session limit has reset",
            ),
            _ => (
                ["New week, clean slate", "Weekly limit reset · full tank"],
                "Weekly limit has reset",
            ),
        };
        return notice(Kind::JustReset, fun.map(String::from).into(), plain.into());
    }
    // 7. Playful only.
    if f.late_night && playful {
        let hour = now.format("%-I %p");
        let fun = vec![
            format!("It's {hour} · the bugs can wait till morning"),
            format!("Night owl mode · still going at {hour}"),
        ];
        return notice(Kind::LateNight, fun, String::new());
    }
    // 8.
    if let Some(w) = seven.filter(|w| {
        !w.is_expired(now) && w.resets_at - now < Duration::hours(24) && week <= 50
    }) {
        let rest = 100 - week;
        let day = if w.resets_at.date_naive() == now.date_naive() { "today" } else { "tomorrow" };
        let fun = vec![
            format!("Use it or lose it · {rest}% left, resets {day}"),
            format!("{rest}% still on the table · resets {day}"),
        ];
        return notice(Kind::LotsLeft, fun, format!("Week resets {day} · {rest}% unused"));
    }
    // 9.
    if f.tip {
        let fun = vec![
            "Tip: double-click empty space to shrink me".into(),
            "Psst · double-click empty space to collapse".into(),
        ];
        return notice(Kind::Tip, fun, "Tip: double-click empty space to collapse".into());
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
    const SESSION: Duration = Duration::hours(5);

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
        let begun = self.resets_at? - Self::SESSION;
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
    fn lines(f: &Facts) -> Option<(Kind, Vec<String>, String)> {
        let n = choose(f, true)?;
        let fun = (0..n.variants()).map(|i| n.text(true, i).to_string()).collect();
        Some((n.kind, fun, n.text(false, 0).to_string()))
    }

    fn plain(f: &Facts) -> String {
        choose(f, false).map(|n| n.text(false, 0).to_string()).unwrap_or_default()
    }

    #[test]
    fn red_is_plain() {
        let (kind, fun, text) = lines(&facts(limits(100.0, 42, 45.0, 3 * DAY))).unwrap();
        assert_eq!((kind, fun.len()), (Kind::LimitReached, 0));
        assert_eq!(text, "Session limit reached · resets in 42m");
        assert_eq!(plain(&facts(limits(100.0, 42, 100.0, 28 * 60))), "Weekly limit reached · resets in 1d 4h");
        assert_eq!(plain(&facts(limits(100.0, 42, 100.0, 10))), "Session limit reached · resets in 42m");
        assert_eq!(plain(&facts(limits(10.0, 42, 98.0, DAY))), "Weekly limit almost reached · 2% left");
        assert_eq!(plain(&facts(limits(91.0, 42, 40.0, DAY))), "Session limit almost reached · 9% left");
        assert_eq!(plain(&facts(limits(95.0, 42, 80.0, DAY))), "Session & weekly limits almost reached");
    }

    #[test]
    fn fast_session() {
        let mut f = facts(limits(62.0, 180, 45.0, 3 * DAY));
        f.runs_out = Some(Duration::minutes(25));
        let (kind, fun, text) = lines(&f).unwrap();
        assert_eq!(kind, Kind::FastSession);
        assert_eq!(fun[0], "Speedrun mode · session runs out in ~25m");
        assert_eq!((fun.len(), text.as_str()), (3, "At this pace the session runs out in ~25m"));
        // Over an hour, after the reset, or hardly used: not shown.
        f.runs_out = Some(Duration::minutes(61));
        assert_eq!(choose(&f, true), None);
        f.runs_out = Some(Duration::minutes(25));
        f.limits = limits(62.0, 20, 45.0, 3 * DAY);
        assert_eq!(choose(&f, true), None);
        f.limits = limits(29.0, 180, 45.0, 3 * DAY);
        assert_eq!(choose(&f, true), None);
        // Before "getting high", after red.
        f.limits = limits(80.0, 180, 45.0, 3 * DAY);
        assert_eq!(choose(&f, true).unwrap().kind, Kind::FastSession);
        f.limits = limits(90.0, 180, 45.0, 3 * DAY);
        assert_eq!(choose(&f, true).unwrap().kind, Kind::AlmostReached);
    }

    #[test]
    fn fast_week() {
        // 5 days left: 28.6 % of the week is over.
        let (kind, fun, text) = lines(&facts(limits(10.0, 60, 60.0, 5 * DAY))).unwrap();
        assert_eq!(kind, Kind::FastWeek);
        assert_eq!(
            fun,
            [
                "Payday energy · 60% of the week used",
                "Weekly budget on fast-forward · 60% used",
                "60% gone by Tuesday · pace yourself"
            ]
        );
        assert_eq!(text, "60% of weekly limit used by Tuesday");
        assert_eq!(choose(&facts(limits(10.0, 60, 53.0, 5 * DAY)), true), None);
        // 25 points ahead, but below 40 %.
        assert_eq!(choose(&facts(limits(10.0, 60, 39.0, 7 * DAY - 60)), true), None);
    }

    #[test]
    fn getting_high() {
        let (kind, fun, text) = lines(&facts(limits(10.0, 60, 82.0, DAY))).unwrap();
        assert_eq!(kind, Kind::GettingHigh);
        assert_eq!(fun, ["Weekly limit getting cozy · 18% left", "Weekly running a bit low · 18% left"]);
        assert_eq!(text, "Weekly usage is getting high · 18% left");
        assert_eq!(plain(&facts(limits(77.0, 60, 40.0, 3 * DAY))), "Session usage is getting high · 23% left");
        let (_, fun, text) = lines(&facts(limits(80.0, 60, 76.0, DAY))).unwrap();
        assert_eq!(fun[0], "Both limits getting cozy");
        assert_eq!(text, "Session & weekly usage are getting high");
        assert_eq!(choose(&facts(limits(74.0, 60, 74.0, DAY)), true), None);
    }

    #[test]
    fn resets() {
        let mut f = facts(limits(0.0, 300, 45.0, 3 * DAY));
        f.resets.session = true;
        let (kind, fun, text) = lines(&f).unwrap();
        assert_eq!((kind, fun[0].as_str()), (Kind::JustReset, "Fresh session, full tank"));
        assert_eq!(text, "Session limit has reset");
        f.resets.week = true;
        assert_eq!(plain(&f), "Session & weekly limits have reset");
        f.resets.session = false;
        assert_eq!(plain(&f), "Weekly limit has reset");
        assert_eq!(lines(&f).unwrap().1[0], "New week, clean slate");
        // A warning wins.
        f.limits = limits(80.0, 60, 45.0, 3 * DAY);
        assert_eq!(choose(&f, true).unwrap().kind, Kind::GettingHigh);
    }

    #[test]
    fn blue_ones_in_order() {
        let mut f = facts(limits(10.0, 60, 30.0, 20 * 60));
        f.now = at(14, 0);
        f.late_night = true;
        f.tip = true;
        assert_eq!(choose(&f, true).unwrap().kind, Kind::LateNight);
        assert_eq!(choose(&f, true).unwrap().text(true, 0), "It's 2 PM · the bugs can wait till morning");
        // Never without playful messages.
        assert_eq!(choose(&f, false).unwrap().kind, Kind::LotsLeft);
        f.late_night = false;
        let (_, fun, text) = lines(&f).unwrap();
        assert_eq!(
            fun,
            ["Use it or lose it · 70% left, resets tomorrow", "70% still on the table · resets tomorrow"]
        );
        assert_eq!(text, "Week resets tomorrow · 70% unused");
        f.limits = limits(10.0, 60, 50.0, 9 * 60);
        assert_eq!(plain(&f), "Week resets today · 50% unused");
        // Less than half left, or a day to go: only the tip remains.
        for l in [limits(10.0, 60, 51.0, 9 * 60), limits(10.0, 60, 30.0, DAY), None] {
            f.limits = l;
            assert_eq!(choose(&f, true).unwrap().kind, Kind::Tip);
        }
        assert_eq!(plain(&f), "Tip: double-click empty space to collapse");
        f.tip = false;
        assert_eq!(choose(&f, true), None);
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
