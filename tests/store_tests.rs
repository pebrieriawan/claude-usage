//! Data layer tests: JSONL reader, UsageStore, cache.json, the status line bridge
//! (`claude-usage-bridge.exe`) and `--summary`. Fixtures hold usage lines only, no conversation
//! content.

use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone};
use claude_usage::cache;
use claude_usage::collector::jsonl::{JsonlReader, Usage, UsageEvent};
use claude_usage::collector::{limits, stats_cache};
use claude_usage::colors::Palette;
use claude_usage::format;
use claude_usage::settings::{self, Settings};
use claude_usage::statusline;
use claude_usage::store::{Choice, Days, Range, Snapshot, Tokens, UsageStore, HEATMAP_DAYS};
use claude_usage::view;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn local(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Local> {
    Local.with_ymd_and_hms(y, m, d, h, min, 0).single().unwrap()
}

/// Fixture timestamps are at 12:00–15:00 UTC, so their local date is the same date in every time
/// zone from UTC−11 to UTC+8. 10:00 local on Dec 3 is "today".
fn now() -> DateTime<Local> {
    local(2026, 12, 3, 10, 0)
}

fn fixture_store() -> UsageStore {
    let mut reader = JsonlReader::new();
    let mut store = UsageStore::new();
    store.add(reader.scan_dir(&fixtures().join("projects")));
    store
}

// ---------- JSONL reader ----------

#[test]
fn reads_fixture_tree_recursively_and_dedupes() {
    let store = fixture_store();
    // 18 timestamped lines. Skipped: 1 line copied into another file (same uuid), 1 broken line,
    // and the mode / snapshot lines (no timestamp). Content-block lines of one response (msg_a1,
    // msg_a2) each count, as in `/stats`.
    assert_eq!(store.event_count(), 18);
    let totals = store.totals_by_model(Range::AllTime, now().date_naive());
    let names: Vec<&str> = totals.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(
        names,
        [
            "claude-opus-5-5",
            "claude-sonnet-5",
            "claude-fable-5-2",
            "claude-haiku-5-5"
        ]
    );
    assert_eq!(
        totals[0].1,
        Tokens {
            input: 30,
            output: 340,
            cache_read: 6300,
            cache_write: 460,
            unsplit: 0
        }
    );
    let grand: u64 = totals.iter().map(|(_, t)| t.total()).sum();
    assert_eq!(grand, 8070);
}

#[test]
fn reads_only_new_complete_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let line = |id: &str, out: u64| {
        format!(
            r#"{{"type":"assistant","uuid":"u{id}","timestamp":"2026-12-01T12:00:00Z","sessionId":"s","requestId":"r{id}","message":{{"id":"m{id}","model":"claude-opus-5-5","usage":{{"input_tokens":1,"output_tokens":{out},"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
        )
    };
    let mut f = std::fs::File::create(&path).unwrap();
    writeln!(f, "{}", line("1", 10)).unwrap();
    writeln!(f, "{}", line("2", 20)).unwrap();
    f.flush().unwrap();

    let mut reader = JsonlReader::new();
    assert_eq!(reader.read_file(&path).unwrap().len(), 2);
    assert!(reader.read_file(&path).unwrap().is_empty(), "nothing new");

    // A line still being written (no newline yet) is left for later.
    let third = line("3", 30);
    let (head, tail) = third.split_at(40);
    write!(f, "{head}").unwrap();
    f.flush().unwrap();
    assert!(reader.read_file(&path).unwrap().is_empty());

    writeln!(f, "{tail}").unwrap();
    f.flush().unwrap();
    let new = reader.read_file(&path).unwrap();
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].usage.as_ref().unwrap().output, 30);
    assert_eq!(
        reader.offset(&path),
        Some(std::fs::metadata(&path).unwrap().len())
    );

    // File replaced by a shorter one: start over, but do not count old lines twice.
    drop(f);
    std::fs::write(&path, format!("{}\n{}\n", line("1", 10), line("4", 40))).unwrap();
    let new = reader.read_file(&path).unwrap();
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].usage.as_ref().unwrap().output, 40);
}

#[test]
fn missing_folder_gives_no_events() {
    let mut reader = JsonlReader::new();
    assert!(reader.scan_dir(Path::new("Z:/does/not/exist")).is_empty());
}

// ---------- UsageStore ----------

#[test]
fn snapshot_all_time_from_fixtures() {
    let s = fixture_store().snapshot(None, Range::AllTime, now());

    assert!(s.limits.is_none());
    assert_eq!(s.model_count, 4);
    let names: Vec<&str> = s.models.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, ["Opus 5.5", "Sonnet 5", "Fable 5.2"]);
    assert_eq!(format::share(s.models[0].share), "88.4%"); // 7130 / 8070
    assert_eq!(format::share(s.models[1].share), "11.4%"); // 920 / 8070
    assert_eq!(format::share(s.models[2].share), "0.1%"); // 10 / 8070
                                                          // Shares are taken from all four models,
                                                          // not only the three shown.
    let shown: f64 = s.models.iter().map(|m| m.share).sum();
    assert!((shown - (8060.0 / 8070.0)).abs() < 1e-9);

    let st = &s.stats;
    assert_eq!(st.favorite_model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(st.tokens.total(), 8070);
    assert_eq!(
        st.tokens,
        Tokens {
            input: 54,
            output: 656,
            cache_read: 6800,
            cache_write: 560,
            unsplit: 0
        }
    );
    // session-a, session-b and session-c (which has no usage at all).
    assert_eq!(st.sessions, 3);
    assert_eq!((st.active_days, st.span_days), (4, 6)); // Nov 28 – Dec 3
                                                        // Most messages: user, assistant (incl.
                                                        // synthetic / no usage), attachment.
    assert_eq!(st.most_active_day, Some((date(2026, 11, 28), 9)));
    // session-b: Dec 1 11:58 (user line) → Dec 2 14:00 (queue-operation line).
    assert_eq!(st.longest_session_secs, 26 * 3600 + 2 * 60);
    assert_eq!(format::duration(st.longest_session_secs), "1d 2h 2m");
    assert_eq!((st.longest_streak, st.current_streak), (2, 2));

    // Line chart: one point per day from the first event to today, per top model.
    assert_eq!(s.daily.len(), 6);
    assert_eq!(s.daily[0].date, date(2026, 11, 28));
    assert_eq!(s.daily[0].tokens, vec![6730, 0, 0]);
    assert_eq!(s.daily[1].tokens, vec![0, 920, 0]);
    assert_eq!(s.daily[3].tokens, vec![0, 0, 10]);
    assert_eq!(s.daily[4].tokens, vec![400, 0, 0]); // Haiku is not in the top 3.
    assert_eq!(s.daily[5].date, date(2026, 12, 3));

    // Heatmap: Dec 3 2026 is a Thursday; the last column starts Sunday Nov 29.
    assert_eq!(s.heatmap_start, date(2026, 8, 23));
    let at = |d: NaiveDate| s.heatmap[(d - s.heatmap_start).num_days() as usize];
    assert_eq!(at(date(2026, 11, 28)), 4); // Busiest day.
    assert_eq!(at(date(2026, 11, 29)), 1); // 920 / 6730 = 14%
    assert_eq!(at(date(2026, 12, 1)), 1);
    assert_eq!(at(date(2026, 12, 2)), 1);
    assert_eq!(at(date(2026, 12, 3)), 0);
    assert_eq!(s.heatmap.iter().filter(|l| **l > 0).count(), 4);

    // 30 days: active days are out of the whole range, as in `/stats`.
    let s30 = fixture_store().snapshot(None, Range::Last30Days, now());
    assert_eq!((s30.stats.active_days, s30.stats.span_days), (4, 30));
}

#[test]
fn snapshot_last_7_days_filters_range() {
    let store = fixture_store();
    // Today Dec 5: the range is Nov 29 – Dec 5, so Nov 28 drops out.
    let s = store.snapshot(None, Range::Last7Days, local(2026, 12, 5, 10, 0));
    assert_eq!(s.daily.len(), 7);
    assert_eq!(s.daily[0].date, date(2026, 11, 29));
    assert_eq!(s.stats.tokens.total(), 920 + 10 + 400 + 10);
    assert_eq!(s.models[0].name, "Sonnet 5");
    assert_eq!(s.stats.sessions, 3);
    assert_eq!((s.stats.active_days, s.stats.span_days), (3, 7));
    assert_eq!(s.stats.most_active_day, Some((date(2026, 11, 29), 4)));
    assert_eq!(s.stats.current_streak, 0); // Last active Dec 2, today Dec 5.
    assert_eq!(s.stats.longest_streak, 2);
    // session-a only has Nov 29 12:00:00–12:00:30 inside the range.
    assert_eq!(s.stats.longest_session_secs, 26 * 3600 + 2 * 60);
}

fn ev(ts: DateTime<Local>, session: &str, model: &str, total: u64) -> UsageEvent {
    UsageEvent {
        ts,
        session_id: session.into(),
        message: true,
        usage: Some(Usage {
            model: model.into(),
            input: 0,
            output: total,
            cache_read: 0,
            cache_write: 0,
        }),
    }
}

#[test]
fn most_active_day_counts_messages_not_tokens() {
    let at = |d: u32, h: u32| local(2026, 12, d, h, 0);
    let mut store = UsageStore::new();
    store.add([
        ev(at(1, 9), "s1", "claude-opus-5-5", 1_000_000),
        ev(at(2, 9), "s2", "claude-opus-5-5", 10),
        ev(at(2, 10), "s2", "claude-opus-5-5", 10),
        // A line that is not a message still counts for the session.
        UsageEvent {
            ts: at(2, 15),
            session_id: "s2".into(),
            message: false,
            usage: None,
        },
        // A line without sessionId counts as a message, never as a session.
        UsageEvent {
            ts: at(3, 8),
            session_id: String::new(),
            message: true,
            usage: None,
        },
    ]);
    let st = store.snapshot(None, Range::AllTime, now()).stats;
    assert_eq!(st.most_active_day, Some((date(2026, 12, 2), 2)));
    assert_eq!(st.longest_session_secs, 6 * 3600);
    assert_eq!(st.sessions, 2);
    assert_eq!(st.active_days, 3);
    let dec3 = &store.days()[&date(2026, 12, 3)];
    assert_eq!(dec3.messages, 1);
    assert!(dec3.sessions.is_empty());
}

#[test]
fn streaks_and_heatmap_levels() {
    let today = date(2026, 12, 3);
    let at = |days_ago: i64, total: u64| {
        let d = today - Duration::days(days_ago);
        let ts = Local
            .from_local_datetime(&d.and_hms_opt(9, 0, 0).unwrap())
            .single()
            .unwrap();
        ev(ts, "s", "claude-opus-5-5", total)
    };
    let mut store = UsageStore::new();
    // Run of 3 days long ago, then a run of 2 ending today.
    store.add([at(20, 100), at(19, 24), at(18, 49), at(1, 74), at(0, 75)]);
    let s = store.snapshot(None, Range::AllTime, local(2026, 12, 3, 18, 0));
    assert_eq!((s.stats.longest_streak, s.stats.current_streak), (3, 2));
    assert_eq!((s.stats.active_days, s.stats.span_days), (5, 21));

    let level = |days_ago: i64| {
        let d = today - Duration::days(days_ago);
        s.heatmap[(d - s.heatmap_start).num_days() as usize]
    };
    // Quarters of the busiest day (100): <25 → 1, <50 → 2, <75 → 3, ≤100 → 4.
    assert_eq!(
        [level(20), level(19), level(18), level(1), level(0)],
        [4, 1, 2, 3, 4]
    );
    assert_eq!(s.heatmap.len(), HEATMAP_DAYS);
}

/// Models and Stats each have their own range.
#[test]
fn models_and_stats_ranges_apart() {
    let today = date(2026, 12, 3);
    let at = |days_ago: i64, model: &str, total: u64| {
        let d = today - Duration::days(days_ago);
        let ts = Local.from_local_datetime(&d.and_hms_opt(9, 0, 0).unwrap()).single().unwrap();
        ev(ts, &format!("s{days_ago}"), model, total)
    };
    let mut store = UsageStore::new();
    store.add([at(40, "claude-opus-5-5", 900), at(2, "claude-sonnet-5", 100)]);
    let now = local(2026, 12, 3, 18, 0);
    let choice = Choice { models: Range::Last7Days, stats: Range::AllTime, page: 0 };
    let s = store.snapshot_for(None, choice, now);
    // Models: the last 7 days only.
    assert_eq!(s.models.iter().map(|m| m.model.as_str()).collect::<Vec<_>>(), ["claude-sonnet-5"]);
    assert_eq!(s.daily.len(), 7);
    // Stats: everything.
    assert_eq!((s.range, s.stats_range), (Range::Last7Days, Range::AllTime));
    assert_eq!(s.stats.tokens.total(), 1000);
    assert_eq!((s.stats.active_days, s.stats.span_days), (2, 41));
    assert_eq!(s.stats.favorite_model.as_deref(), Some("claude-opus-5-5"));
    // And the other way round.
    let s = store.snapshot_for(None, Choice { models: Range::AllTime, stats: Range::Last30Days, page: 0 }, now);
    assert_eq!(s.models.len(), 2);
    assert_eq!((s.stats.tokens.total(), s.stats.active_days, s.stats.span_days), (100, 1, 30));
    assert_eq!(s.stats.favorite_model.as_deref(), Some("claude-sonnet-5"));
}

/// The All time calendar a page of 15 weeks at a time; the oldest page starts on the week of the
/// first data.
#[test]
fn calendar_pages() {
    // Wed Dec 2, 2026, first data Mon Sep 8, 2025.
    let today = date(2026, 12, 2);
    let at = |d: NaiveDate, total: u64| {
        let ts = Local.from_local_datetime(&d.and_hms_opt(9, 0, 0).unwrap()).single().unwrap();
        ev(ts, "s", "claude-opus-5-5", total)
    };
    let mut store = UsageStore::new();
    store.add([at(date(2025, 9, 8), 400), at(date(2026, 3, 4), 100), at(date(2026, 3, 5), 50), at(today, 10)]);
    let now = local(2026, 12, 2, 18, 0);
    let page = |page: usize| store.snapshot_for(None, Choice { models: Range::AllTime, stats: Range::AllTime, page }, now);
    let s = page(0);
    assert_eq!((s.heatmap_start, s.heatmap_page, s.heatmap_last_page), (date(2026, 8, 23), 0, 4));
    // stats-page-2.png and stats-page-cross-year.png.
    assert_eq!(page(2).heatmap_start, date(2026, 1, 25));
    assert_eq!(page(3).heatmap_start, date(2025, 10, 12));
    // The oldest: the Sunday before the first day, not 15 weeks further.
    let oldest = page(4);
    assert_eq!((oldest.heatmap_start, oldest.heatmap_page), (date(2025, 9, 7), 4));
    assert_eq!(oldest.heatmap[0], 0);
    assert_eq!(oldest.heatmap[1], 4);
    // Past the oldest: the oldest.
    assert_eq!(page(9).heatmap_page, 4);
    // Levels of each page from its own busiest day.
    let p = page(2);
    let level = |d: NaiveDate| p.heatmap[(d - p.heatmap_start).num_days() as usize];
    assert_eq!((level(date(2026, 3, 4)), level(date(2026, 3, 5))), (4, 3));
    assert_eq!(p.heatmap_days[(date(2026, 3, 4) - p.heatmap_start).num_days() as usize].tokens, 100);
    // Paging never changes the overview.
    assert_eq!(p.stats, s.stats);
    // Only All time has pages.
    let s = store.snapshot_for(None, Choice { models: Range::AllTime, stats: Range::Last30Days, page: 3 }, now);
    assert_eq!((s.heatmap_start, s.heatmap_page), (date(2026, 8, 23), 0));
}

#[test]
fn short_history_has_one_page() {
    let today = date(2026, 12, 2);
    let ts = Local.from_local_datetime(&date(2026, 11, 20).and_hms_opt(9, 0, 0).unwrap()).single().unwrap();
    let mut store = UsageStore::new();
    store.add([ev(ts, "s", "claude-opus-5-5", 10)]);
    let s = store.snapshot_for(None, Choice { page: 2, ..Choice::default() }, local(2026, 12, 2, 18, 0));
    assert_eq!((s.heatmap_page, s.heatmap_last_page), (0, 0));
    assert_eq!(s.heatmap_start, today - Duration::days(101));
    let a = view::activity(&s, today, settings::WidgetSize::Standard);
    assert!(!a.older && !a.newer);
    // Exactly 15 weeks: still one page.
    let s = UsageStore::new().snapshot_for(None, Choice::default(), local(2026, 12, 2, 18, 0));
    assert_eq!(s.heatmap_last_page, 0);
}

#[test]
fn empty_store_snapshot() {
    let s = UsageStore::new().snapshot(None, Range::AllTime, now());
    assert!(s.models.is_empty());
    assert!(s.daily.is_empty());
    assert!(s.heatmap.iter().all(|l| *l == 0));
    assert_eq!(s.stats.sessions, 0);
    assert_eq!(s.stats.favorite_model, None);
    assert_eq!(s.last_event, None);
}

#[test]
fn ranges_cycle() {
    assert_eq!(Range::AllTime.next(), Range::Last30Days);
    assert_eq!(Range::Last30Days.next(), Range::Last7Days);
    assert_eq!(Range::Last7Days.next(), Range::AllTime);
    assert_eq!(
        Range::Last30Days.start(date(2026, 12, 3)),
        Some(date(2026, 11, 4))
    );
    assert_eq!(Range::from_arg("7d"), Some(Range::Last7Days));
    assert_eq!(Range::from_arg("30D"), Some(Range::Last30Days));
    assert_eq!(Range::from_arg("all"), Some(Range::AllTime));
    assert_eq!(Range::from_arg("14d"), None);
}

// ---------- cache.json ----------

/// Store with `archive` as the loaded cache and the JSONL under `dir` as live data.
fn store_with(archive: Days, dir: &Path) -> UsageStore {
    let mut store = UsageStore::new();
    store.set_archive(archive);
    store.add(JsonlReader::new().scan_dir(dir));
    store
}

fn summary_of(dir: &Path) -> Days {
    store_with(Days::new(), dir).days().clone()
}

#[test]
fn cache_keeps_all_time_when_jsonl_is_deleted() {
    let full = fixture_store();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(cache::FILE_NAME);
    cache::save(&path, full.days()).unwrap();

    // Claude Code deletes one project folder; the other one is still there.
    // - proj-a gone: proj-b holds a copy of one Nov 28 line, so Nov 28 is in both, with fewer
    //   tokens and messages live; session-c keeps Nov 29 live.
    // - proj-b gone: Dec 1 and Dec 2 (and session-c) exist only in the cache.
    let projects = fixtures().join("projects");
    for (left, cache_only) in [("proj-b", 0), ("proj-a", 2)] {
        let store = store_with(cache::load(&path).unwrap(), &projects.join(left));
        assert_eq!(store.cache_only_days(), cache_only, "{left}");
        for range in [Range::AllTime, Range::Last30Days, Range::Last7Days] {
            assert_eq!(
                store.snapshot(None, range, now()),
                full.snapshot(None, range, now()),
                "{left} {range:?}"
            );
        }
        let st = store.snapshot(None, Range::AllTime, now()).stats;
        assert_eq!((st.tokens.total(), st.sessions), (8070, 3), "{left}");
    }
}

#[test]
fn stale_cache_is_not_counted_twice() {
    let projects = fixtures().join("projects");
    let full = fixture_store();
    // Cache saved when only proj-a existed, now everything is live.
    let old = summary_of(&projects.join("proj-a"));
    let store = store_with(old.clone(), &projects);
    assert_eq!(store.days(), full.days());
    assert_eq!(
        store
            .snapshot(None, Range::AllTime, now())
            .stats
            .tokens
            .total(),
        8070
    );
    // Same cache and same JSONL again (a normal restart): nothing changes.
    let again = store_with(full.days().clone(), &projects);
    assert_eq!(again.days(), full.days());
    assert_eq!(again.cache_only_days(), 0);
}

#[test]
fn cache_file_round_trip_and_bad_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub").join(cache::FILE_NAME);
    assert!(cache::load(&path).is_none(), "missing file");

    let days = fixture_store().days().clone();
    cache::save(&path, &days).unwrap();
    assert_eq!(cache::load(&path), Some(days));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with(r#"{"version":2,"days":{"2026-11-28":{"models":"#));
    // No temp files left behind.
    assert_eq!(
        std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
        1
    );

    // Another version is ignored (and left alone).
    std::fs::write(&path, r#"{"version":999,"days":{}}"#).unwrap();
    assert!(cache::load(&path).is_none());
    assert!(path.exists());

    // A broken file is moved aside instead of being overwritten later.
    std::fs::write(&path, "{not json").unwrap();
    assert!(cache::load(&path).is_none());
    assert!(!path.exists());
    assert_eq!(
        std::fs::read_to_string(path.with_file_name(cache::BROKEN_NAME)).unwrap(),
        "{not json"
    );
}

// ---------- stats-cache.json import ----------

fn fixture_stats_cache() -> Days {
    stats_cache::load(&fixtures().join(stats_cache::FILE_NAME))
}

fn fixture_store_with_stats_cache() -> UsageStore {
    let mut store = fixture_store();
    store.import_missing(fixture_stats_cache());
    store
}

fn only_total(n: u64) -> Tokens {
    Tokens {
        unsplit: n,
        ..Tokens::default()
    }
}

#[test]
fn stats_cache_parser_is_tolerant() {
    let days = fixture_stats_cache();
    // Kept: numbers, numeric strings, floats. Dropped: <synthetic>, negative, zero, null, bad
    // dates, non-object entries, days left with no model.
    let dates: Vec<NaiveDate> = days.keys().copied().collect();
    assert_eq!(
        dates,
        [date(2026, 11, 20), date(2026, 11, 21), date(2026, 11, 28)]
    );
    let nov20 = &days[&date(2026, 11, 20)];
    assert_eq!(nov20.models.len(), 2);
    assert_eq!(nov20.models["claude-opus-5-5"], only_total(5000));
    assert_eq!(nov20.models["claude-sonnet-5"], only_total(100));
    assert_eq!(
        days[&date(2026, 11, 21)].models["claude-opus-5-5"],
        only_total(1000)
    );
    // Of the sessions only their number is known, and not for every day.
    assert_eq!(nov20.session_count, Some(3));
    assert_eq!(days[&date(2026, 11, 21)].session_count, None);
    assert!(days
        .values()
        .all(|d| d.sessions.is_empty() && d.messages == 0));

    // Missing, broken or odd files give no days.
    let dir = tempfile::tempdir().unwrap();
    assert!(stats_cache::load(&dir.path().join("missing.json")).is_empty());
    for bad in ["{not json", "[]", r#"{"dailyModelTokens":5}"#, ""] {
        let p = dir.path().join("bad.json");
        std::fs::write(&p, bad).unwrap();
        assert!(stats_cache::load(&p).is_empty(), "{bad}");
    }
}

#[test]
fn stats_cache_fills_only_missing_days() {
    let full = fixture_store();
    let mut store = fixture_store();
    // Nov 28 is in the JSONL, so its stats-cache value (999999) is ignored.
    assert_eq!(store.import_missing(fixture_stats_cache()), 2);
    assert_eq!(
        store.days()[&date(2026, 11, 28)],
        full.days()[&date(2026, 11, 28)]
    );
    assert_eq!(store.import_missing(fixture_stats_cache()), 0, "only once");
    assert_eq!(store.cache_only_days(), 2);

    let s = store.snapshot(None, Range::AllTime, now());
    let st = &s.stats;
    assert_eq!(st.tokens.total(), 8070 + 5000 + 100 + 1000);
    assert_eq!(st.tokens.unsplit, 6100);
    assert_eq!(st.tokens.input, 54); // The split itself is JSONL-only.
                                     // Sessions, longest session and most active day stay
                                     // JSONL-only.
    assert_eq!(st.sessions, 3);
    assert_eq!(st.longest_session_secs, 26 * 3600 + 2 * 60);
    assert_eq!(st.most_active_day, Some((date(2026, 11, 28), 9)));
    // The imported days are active days (Nov 20 – Dec 3 = 14 days).
    assert_eq!((st.active_days, st.span_days), (6, 14));
    // The Models section does not use them: same rows, shares and chart (from Nov 28) as without
    // the import, in every range.
    for range in [Range::AllTime, Range::Last30Days, Range::Last7Days] {
        let (with, without) = (
            store.snapshot(None, range, now()),
            full.snapshot(None, range, now()),
        );
        assert_eq!(with.models, without.models, "{range:?}");
        assert_eq!(with.model_count, without.model_count, "{range:?}");
        assert_eq!(with.daily, without.daily, "{range:?}");
    }
    assert_eq!(s.daily[0].date, date(2026, 11, 28));
    let at = |d: NaiveDate| s.heatmap[(d - s.heatmap_start).num_days() as usize];
    assert_eq!(at(date(2026, 11, 20)), 4); // 5100 / 6730 = 76%
    assert_eq!(at(date(2026, 11, 21)), 1);
    // The card over a heatmap day uses the same data.
    let day = |d: NaiveDate| s.heatmap_days[(d - s.heatmap_start).num_days() as usize];
    let shown = |m, d| (day(date(2026, m, d)).tokens, day(date(2026, m, d)).sessions);
    // Sessions from dailyActivity; not known on Nov 21.
    assert_eq!((shown(11, 20), shown(11, 21)), ((5100, 3), (1000, 0)));
    // In the JSONL: its own count, not the 99 of dailyActivity.
    let jsonl = full.days()[&date(2026, 11, 28)].sessions.len() as u64;
    assert_eq!((shown(11, 28), shown(11, 22)), ((6730, jsonl), (0, 0)));

    // Saved to cache.json and loaded again: kept, and not imported twice.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(cache::FILE_NAME);
    cache::save(&path, store.days()).unwrap();
    let mut again = store_with(cache::load(&path).unwrap(), &fixtures().join("projects"));
    assert_eq!(again.import_missing(fixture_stats_cache()), 0);
    assert_eq!(again.days(), store.days());

    // A cache.json from before the number of sessions was read: filled in.
    let mut old = store.days().clone();
    for day in old.values_mut() {
        day.session_count = None;
    }
    let mut again = store_with(old, &fixtures().join("projects"));
    assert_eq!(again.import_missing(fixture_stats_cache()), 0);
    assert_eq!(again.days(), store.days());

    // Imported days only: nothing in Models; Stats has the totals, but no split, messages or
    // sessions.
    let mut only = UsageStore::new();
    only.import_missing(fixture_stats_cache());
    let s = only.snapshot(None, Range::AllTime, now());
    assert_eq!(s.stats.most_active_day, None);
    assert_eq!(s.stats.sessions, 0);
    let v = view::stats(&s);
    assert_eq!(v.most_active_day, "–");
    assert_eq!(v.longest_session, "–");
    assert_eq!((v.favorite.as_str(), v.total.as_str()), ("Opus 5.5", "1.0M"));
    assert!(v.tokens.is_empty());
    assert!(s.models.is_empty() && s.daily.is_empty());
    assert_eq!(s.model_count, 0);
}

// ---------- --summary ----------

fn run_summary(app_dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_claude-usage"))
        .arg("--summary")
        .args(args)
        .env("CLAUDE_CONFIG_DIR", fixtures())
        .env("CLAUDE_USAGE_DIR", app_dir)
        .output()
        .unwrap()
}

#[test]
fn summary_range_option_and_cache() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_summary(dir.path(), &["7d"]);
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("== Last 7 days =="));
    assert!(!text.contains("== All time =="));
    assert!(text.contains("18 events"));
    // Nov 20 and Nov 21 come from tests/fixtures/stats-cache.json.
    assert!(text.contains("6 days, 2 only in cache (2 imported now"));
    assert_eq!(
        cache::load(&dir.path().join(cache::FILE_NAME)).as_ref(),
        Some(fixture_store_with_stats_cache().days())
    );

    // Second run: the imported days are in cache.json now, nothing new.
    let text = String::from_utf8(run_summary(dir.path(), &[]).stdout).unwrap();
    assert!(text.contains("6 days, 2 only in cache (0 imported now"));
    for label in ["== All time ==", "== Last 30 days ==", "== Last 7 days =="] {
        assert!(text.contains(label), "{label}");
    }
    assert!(text.contains("* Days imported from stats-cache.json"));

    let out = run_summary(dir.path(), &["14d"]);
    assert_eq!(out.status.code(), Some(2));
}

// ---------- status line bridge ----------

fn run_statusline(app_dir: &Path, input: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_claude-usage-bridge"))
        .env("CLAUDE_USAGE_DIR", app_dir)
        .env_remove(statusline::CHAINED_VAR)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "must never fail hard");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn update_limits_file_from_fixture() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub").join(limits::FILE_NAME);
    let input = std::fs::read_to_string(fixtures().join("statusline.json")).unwrap();
    let l = statusline::update_limits_file(&path, &input, 1_764_800_000).unwrap();
    assert_eq!(l.five_hour.unwrap().resets_at, 4_102_444_800);
    assert_eq!(limits::read_file(&path), Some(l));
}

#[test]
fn statusline_writes_limits_json() {
    let dir = tempfile::tempdir().unwrap();
    let app_dir = dir.path().join("ClaudeUsage"); // Does not exist yet.
    let input = std::fs::read_to_string(fixtures().join("statusline.json")).unwrap();

    let out = run_statusline(&app_dir, &input);
    assert_eq!(out, "Claude Usage connected");

    let path = app_dir.join(limits::FILE_NAME);
    let l = limits::load(&path).expect("limits.json written");
    let five = l.five_hour.unwrap();
    assert!((five.used_pct - 42.6).abs() < 1e-4);
    assert_eq!(five.resets_at.timestamp(), 4_102_444_800);
    assert_eq!(format::percent(l.seven_day.unwrap().used_pct), 12);
    assert!((Local::now() - l.updated_at).num_seconds().abs() < 60);
    // No temp files left behind.
    assert_eq!(std::fs::read_dir(&app_dir).unwrap().count(), 1);

    // Input without rate_limits (before the first response) keeps the file.
    let before = std::fs::read(&path).unwrap();
    let out = run_statusline(&app_dir, r#"{"model":{"id":"claude-opus-5-5"}}"#);
    assert_eq!(out, "Claude Usage connected");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn statusline_bad_input_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    for input in ["this is not json", ""] {
        assert_eq!(run_statusline(dir.path(), input), statusline::CONNECTED);
    }
    assert!(!dir.path().join(limits::FILE_NAME).exists());
}

#[test]
fn statusline_prints_only_the_old_status_line() {
    let dir = tempfile::tempdir().unwrap();
    let input = std::fs::read_to_string(fixtures().join("statusline.json")).unwrap();
    let path = dir.path().join(limits::FILE_NAME);
    // The second one prints nothing: still nothing of ours.
    for (command, want) in [("echo OLD-STATUS", "OLD-STATUS\r\n"), ("exit 1", "")] {
        Settings {
            previous_status_line: Some(serde_json::json!({"type":"command","command":command})),
            ..Settings::default()
        }
        .save(&dir.path().join(settings::FILE_NAME))
        .unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(run_statusline(dir.path(), &input), want);
        let l = limits::load(&path).expect("limits.json written");
        assert_eq!(format::percent(l.five_hour.unwrap().used_pct), 43);
    }
}

#[test]
fn model_ids_in_order_of_first_use() {
    let mut store = UsageStore::new();
    store.add([
        ev(local(2026, 11, 2, 9, 0), "s1", "claude-sonnet-5", 10),
        ev(local(2026, 11, 1, 9, 0), "s1", "claude-opus-5-5", 10),
        ev(local(2026, 11, 1, 10, 0), "s1", "claude-fable-5-2", 10),
        ev(local(2026, 11, 3, 9, 0), "s2", "claude-opus-5-5", 10),
    ]);
    assert_eq!(
        store.model_ids(),
        ["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5"]
    );
}

// ---------- Model names and colors ----------

const OPUS: [u8; 3] = [0xD9, 0x77, 0x57];
const OPUS_60: [u8; 3] = [0xE5, 0xAA, 0x96];
const SONNET: [u8; 3] = [0x7C, 0x6C, 0xF0];

fn store_of(models: &[(&str, u64, u32)]) -> UsageStore {
    let mut store = UsageStore::new();
    store.add(
        models
            .iter()
            .map(|(id, total, day)| ev(local(2026, 11, *day, 9, 0), "s1", id, *total)),
    );
    store
}

fn rows_of(store: &UsageStore, s: &Snapshot) -> Vec<view::ModelRowView> {
    view::model_rows(&s.models, &Palette::new(store.model_ids()))
}

#[test]
fn ids_with_and_without_a_date_are_one_model() {
    let mut store = store_of(&[
        ("claude-opus-5-6", 300, 29),
        ("claude-opus-5-6-20270115", 250, 29),
        ("claude-opus-5-6-20270115", 50, 30),
        ("claude-opus-5-5", 400, 30),
        ("claude-nova-1", 100, 30),
        ("claude-nova-1-20270115", 50, 30),
        ("claude-haiku-6", 50, 30),
    ]);
    let s = store.snapshot(None, Range::AllTime, local(2026, 11, 30, 18, 0));
    let rows: Vec<_> = rows_of(&store, &s)
        .into_iter()
        .map(|r| (r.name, r.share, r.color.light))
        .collect();
    let row = |name: &str, share: &str, color| (name.to_string(), share.to_string(), color);
    assert_eq!(
        rows,
        [
            row("Opus 5.6", "50.0%", OPUS),
            row("Opus 5.5", "33.3%", OPUS_60),
            // A new family: the first spare color.
            row("Nova 1", "12.5%", [0x5B, 0x6C, 0xE0]),
        ]
    );
    assert_eq!(s.model_count, 4);
    // Chart and the card over it.
    let daily: Vec<_> = s.daily.iter().map(|d| d.tokens.clone()).collect();
    assert_eq!(daily, [[550, 0, 0], [50, 400, 150]]);
    let chart = view::chart(&s.daily, s.models.len(), Some(0), (310.0, 96.0), s.range);
    assert_eq!(chart.days[0].points[0].1, "550");
    // Opus 5.5 is ahead of either id of Opus 5.6, not of both together.
    assert_eq!(view::stats(&s).favorite, "Opus 5.6");

    // The same in days imported from stats-cache.json.
    store.import_missing(stats_cache::parse(&serde_json::json!({"dailyModelTokens": [
        {"date": "2026-11-01", "tokensByModel": {
            "claude-sonnet-5-1": 500, "claude-sonnet-5-1-20270115": 500, "claude-opus-5-5": 200}}
    ]})));
    let s = store.snapshot(None, Range::AllTime, local(2026, 11, 30, 18, 0));
    assert_eq!(s.stats.favorite_model.as_deref(), Some("claude-sonnet-5-1"));
    // Not in the Models list: the family's full color.
    let palette = Palette::new(store.model_ids());
    let fav = view::favorite_color(&s, &rows_of(&store, &s), &palette);
    assert_eq!(fav.map(|c| c.light), Some(SONNET));
}

#[test]
fn colours_follow_the_models_shown() {
    let store = store_of(&[
        ("claude-opus-5-6", 900, 1),
        ("claude-opus-5-5", 800, 1),
        ("claude-opus-5", 500, 29),
        ("claude-opus-4-5", 400, 29),
        ("claude-sonnet-5", 300, 29),
    ]);
    let snapshot = |range| store.snapshot(None, range, local(2026, 11, 30, 18, 0));
    let colors = |s: &Snapshot| -> Vec<_> {
        let rows = rows_of(&store, s);
        rows.into_iter().map(|r| (r.name, r.color.light)).collect()
    };
    let want = |v: [(&str, [u8; 3]); 3]| v.map(|(n, c)| (n.to_string(), c));

    // Opus 5.6 and 5.5 are in the data, but not in the last 7 days.
    let week = snapshot(Range::Last7Days);
    let shown = want([("Opus 5", OPUS), ("Opus 4.5", OPUS_60), ("Sonnet 5", SONNET)]);
    assert_eq!(colors(&week), shown);
    // All three from one family: three shades.
    let all = want([
        ("Opus 5.6", OPUS),
        ("Opus 5.5", OPUS_60),
        ("Opus 5", [0xEC, 0xC6, 0xB9]),
    ]);
    assert_eq!(colors(&snapshot(Range::AllTime)), all);

    // A focused line still points at its own row, so at the same color.
    for i in 0..3 {
        let c = view::chart(&week.daily, week.models.len(), Some(i), (310.0, 96.0), week.range);
        assert_eq!((c.lines.len(), c.lines[0].model, c.area_model), (1, i, i));
    }
    // The favorite's dot is as in the list.
    let palette = Palette::new(store.model_ids());
    let fav = view::favorite_color(&week, &rows_of(&store, &week), &palette);
    assert_eq!(fav.map(|c| c.light), Some(OPUS));
}
