//! Data layer tests: JSONL reader, UsageStore, cache.json, the status line
//! bridge (`claude-usage-bridge.exe`) and `--summary`.
//! Fixtures hold usage lines only, no conversation content.

use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone};
use claude_usage::cache;
use claude_usage::collector::jsonl::{JsonlReader, UsageEvent};
use claude_usage::collector::limits;
use claude_usage::format;
use claude_usage::store::{Days, Range, Tokens, UsageStore, HEATMAP_DAYS};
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

/// Fixture timestamps are at 12:00–15:00 UTC, so their local date is the same
/// date in every time zone from UTC−11 to UTC+8. 10:00 local on Dec 3 is "today".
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
    // 6 unique responses: 2 repeated lines, 1 copy in another file, 1 synthetic,
    // 1 broken line and 1 line without usage are skipped.
    assert_eq!(store.event_count(), 6);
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
            input: 15,
            output: 190,
            cache_read: 3300,
            cache_write: 260
        }
    );
    let grand: u64 = totals.iter().map(|(_, t)| t.total()).sum();
    assert_eq!(grand, 4705);
}

#[test]
fn reads_only_new_complete_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    let line = |id: &str, out: u64| {
        format!(
            r#"{{"type":"assistant","timestamp":"2026-12-01T12:00:00Z","sessionId":"s","requestId":"r{id}","message":{{"id":"m{id}","model":"claude-opus-5-5","usage":{{"input_tokens":1,"output_tokens":{out},"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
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
    assert_eq!(new[0].output, 30);
    assert_eq!(
        reader.offset(&path),
        Some(std::fs::metadata(&path).unwrap().len())
    );

    // File replaced by a shorter one: start over, but do not count old lines twice.
    drop(f);
    std::fs::write(&path, format!("{}\n{}\n", line("1", 10), line("4", 40))).unwrap();
    let new = reader.read_file(&path).unwrap();
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].output, 40);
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
    assert_eq!(format::share(s.models[0].share), "80%"); // 3765 / 4705
    assert_eq!(format::share(s.models[1].share), "20%"); // 920 / 4705
    assert_eq!(format::share(s.models[2].share), "0.2%"); // 10 / 4705
                                                          // Shares are taken from all four models, not only the three shown.
    let shown: f64 = s.models.iter().map(|m| m.share).sum();
    assert!((shown - (4695.0 / 4705.0)).abs() < 1e-9);

    let st = &s.stats;
    assert_eq!(st.favorite_model.as_deref(), Some("Opus 5.5"));
    assert_eq!(st.tokens.total(), 4705);
    assert_eq!(
        st.tokens,
        Tokens {
            input: 39,
            output: 506,
            cache_read: 3800,
            cache_write: 360
        }
    );
    assert_eq!(st.sessions, 2);
    assert_eq!((st.active_days, st.span_days), (4, 6)); // Nov 28 – Dec 3
    assert_eq!(st.most_active_day, Some((date(2026, 11, 28), 3365)));
    // session-b: Dec 1 12:00 → Dec 2 13:00.
    assert_eq!(st.longest_session_secs, 25 * 3600);
    assert_eq!(format::duration(st.longest_session_secs), "1d 1h 0m");
    assert_eq!((st.longest_streak, st.current_streak), (2, 2));

    // Line chart: one point per day from the first event to today, per top model.
    assert_eq!(s.daily.len(), 6);
    assert_eq!(s.daily[0].date, date(2026, 11, 28));
    assert_eq!(s.daily[0].tokens, vec![3365, 0, 0]);
    assert_eq!(s.daily[1].tokens, vec![0, 920, 0]);
    assert_eq!(s.daily[3].tokens, vec![0, 0, 10]);
    assert_eq!(s.daily[4].tokens, vec![400, 0, 0]); // haiku is not in the top 3
    assert_eq!(s.daily[5].date, date(2026, 12, 3));

    // Heatmap: Dec 3 2026 is a Thursday; the last column starts Sunday Nov 29.
    assert_eq!(s.heatmap_start, date(2026, 8, 23));
    let at = |d: NaiveDate| s.heatmap[(d - s.heatmap_start).num_days() as usize];
    assert_eq!(at(date(2026, 11, 28)), 4); // busiest day
    assert_eq!(at(date(2026, 11, 29)), 2); // 920 / 3365 = 27%
    assert_eq!(at(date(2026, 12, 1)), 1);
    assert_eq!(at(date(2026, 12, 2)), 1);
    assert_eq!(at(date(2026, 12, 3)), 0);
    assert_eq!(s.heatmap.iter().filter(|l| **l > 0).count(), 4);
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
    assert_eq!(s.stats.sessions, 2);
    assert_eq!((s.stats.active_days, s.stats.span_days), (3, 7));
    assert_eq!(s.stats.current_streak, 0); // last active Dec 2, today Dec 5
    assert_eq!(s.stats.longest_streak, 2);
    // session-a only has Nov 29 inside the range.
    assert_eq!(s.stats.longest_session_secs, 25 * 3600);
}

fn ev(ts: DateTime<Local>, session: &str, model: &str, total: u64) -> UsageEvent {
    UsageEvent {
        ts,
        session_id: session.into(),
        model: model.into(),
        input: 0,
        output: total,
        cache_read: 0,
        cache_write: 0,
    }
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

    // Claude Code deletes proj-a (session-a, Nov 28–29). proj-b still holds a
    // copy of one Nov 28 line, so Nov 28 is in both, with fewer tokens live.
    let store = store_with(
        cache::load(&path).unwrap(),
        &fixtures().join("projects").join("proj-b"),
    );
    assert_eq!(store.cache_only_days(), 1); // Nov 29
    for range in [Range::AllTime, Range::Last30Days] {
        assert_eq!(
            store.snapshot(None, range, now()),
            full.snapshot(None, range, now()),
            "{range:?}"
        );
    }
    assert_eq!(
        store
            .snapshot(None, Range::AllTime, now())
            .stats
            .tokens
            .total(),
        4705
    );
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
        4705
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
    assert!(text.starts_with(r#"{"version":1,"days":{"2026-11-28":{"models":"#));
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
    assert!(text.contains("6 events"));
    assert!(text.contains("4 days, 0 only in cache"));
    assert_eq!(
        cache::load(&dir.path().join(cache::FILE_NAME)).as_ref(),
        Some(fixture_store().days())
    );

    let text = String::from_utf8(run_summary(dir.path(), &[]).stdout).unwrap();
    for label in ["== All time ==", "== Last 30 days ==", "== Last 7 days =="] {
        assert!(text.contains(label), "{label}");
    }

    let out = run_summary(dir.path(), &["14d"]);
    assert_eq!(out.status.code(), Some(2));
}

// ---------- status line bridge ----------

fn run_statusline(app_dir: &Path, input: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_claude-usage-bridge"))
        .env("CLAUDE_USAGE_DIR", app_dir)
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
    let l = claude_usage::statusline::update_limits_file(&path, &input, 1_764_800_000).unwrap();
    assert_eq!(l.five_hour.unwrap().resets_at, 4_102_444_800);
    assert_eq!(limits::read_file(&path), Some(l));
}

#[test]
fn statusline_writes_limits_json() {
    let dir = tempfile::tempdir().unwrap();
    let app_dir = dir.path().join("ClaudeUsage"); // does not exist yet
    let input = std::fs::read_to_string(fixtures().join("statusline.json")).unwrap();

    let out = run_statusline(&app_dir, &input);
    assert_eq!(out, "Session 43% · Week 12%");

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
    assert_eq!(out, "Session 43% · Week 12%");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn statusline_bad_input_prints_nothing() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(run_statusline(dir.path(), "this is not json"), "");
    assert_eq!(run_statusline(dir.path(), ""), "");
    assert!(!dir.path().join(limits::FILE_NAME).exists());
}
