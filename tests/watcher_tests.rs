//! File watcher tests: lines appended to the history and a new
//! `limits.json` reach the sink within a second, partial lines wait, and
//! files that are not ours are ignored. Everything runs in a temporary
//! folder. Lines hold usage only, no conversation content.

use claude_usage::collector::limits::{LimitsFile, WindowFile};
use claude_usage::statusline;
use claude_usage::store::UsageStore;
use claude_usage::watcher::{self, Change, Sources};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// A change must reach the window within a second.
const LIMIT: Duration = Duration::from_secs(1);

fn line(uuid: &str, model: &str, output: u64) -> String {
    let ts = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    format!(
        r#"{{"type":"assistant","uuid":"{uuid}","timestamp":"{ts}","sessionId":"s-live","message":{{"model":"{model}","usage":{{"input_tokens":5,"output_tokens":{output},"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
    ) + "\n"
}

fn append(path: &Path, text: &str) {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    f.write_all(text.as_bytes()).unwrap();
    f.flush().unwrap();
}

struct Setup {
    _tmp: tempfile::TempDir,
    sources: Sources,
    rx: Receiver<Change>,
}

impl Setup {
    /// A Claude folder (with `projects` if `history`), an app folder, and
    /// the watcher with the same load as the widget's (history only).
    fn new(history: bool) -> Setup {
        let tmp = tempfile::tempdir().unwrap();
        let sources = Sources {
            claude_dir: tmp.path().join("claude"),
            app_dir: tmp.path().join("app"),
            account_file: tmp.path().join(".claude.json"),
        };
        std::fs::create_dir_all(&sources.claude_dir).unwrap();
        std::fs::write(&sources.account_file, "{}").unwrap();
        if history {
            append(
                &sources.projects().join("p1").join("s1.jsonl"),
                &line("u0", "claude-opus-5-5", 100),
            );
        }
        let (tx, rx) = mpsc::channel();
        let projects = sources.projects();
        watcher::spawn(
            sources.clone(),
            move |reader| {
                let mut store = UsageStore::new();
                store.add(reader.scan_dir(&projects));
                store
            },
            move |c| {
                let _ = tx.send(c);
            },
        )
        .unwrap();
        let s = Setup {
            _tmp: tmp,
            sources,
            rx,
        };
        // First the limits as they are, then the history.
        assert!(matches!(s.next(LIMIT), Some(Change::Limits(None))));
        match s.next(Duration::from_secs(5)) {
            Some(Change::Store(store)) => {
                assert_eq!(store.event_count(), usize::from(history))
            }
            other => panic!("expected the history, got {other:?}"),
        }
        s
    }

    fn next(&self, within: Duration) -> Option<Change> {
        match self.rx.recv_timeout(within) {
            Ok(c) => Some(c),
            Err(RecvTimeoutError::Timeout) => None,
            Err(e) => panic!("watcher gone: {e}"),
        }
    }

    /// The next change, and how long it took.
    fn timed(&self, start: Instant) -> (Change, Duration) {
        let c = self.next(LIMIT).expect("no change within a second");
        (c, start.elapsed())
    }

    fn file(&self) -> PathBuf {
        self.sources.projects().join("p1").join("s1.jsonl")
    }
}

fn events(c: Change) -> Vec<claude_usage::collector::jsonl::UsageEvent> {
    match c {
        Change::Events { events, written } => {
            assert!(written.is_some());
            events
        }
        other => panic!("expected new lines, got {other:?}"),
    }
}

#[test]
fn appended_lines_arrive_within_a_second() {
    let s = Setup::new(true);
    // One response written as two lines in a burst: one change.
    let start = Instant::now();
    append(&s.file(), &line("u1", "claude-sonnet-5", 200));
    append(&s.file(), &line("u2", "claude-sonnet-5", 300));
    let (c, took) = s.timed(start);
    let ev = events(c);
    assert_eq!(ev.len(), 2, "only the new lines are read");
    assert_eq!(ev[1].usage.as_ref().unwrap().output, 300);
    assert!(took < LIMIT, "took {took:?}");
    println!("appended lines: {took:?}");
    assert!(
        s.next(Duration::from_millis(300)).is_none(),
        "one change per burst"
    );
}

#[test]
fn a_partial_line_waits_for_its_end() {
    let s = Setup::new(true);
    let full = line("u3", "claude-opus-5-5", 50);
    let (head, tail) = full.split_at(full.len() / 2);
    append(&s.file(), head);
    assert!(
        s.next(Duration::from_millis(500)).is_none(),
        "half a line was read"
    );
    let start = Instant::now();
    append(&s.file(), tail);
    let (c, took) = s.timed(start);
    assert_eq!(events(c).len(), 1);
    assert!(took < LIMIT);
}

#[test]
fn new_files_in_new_folders_are_read() {
    let s = Setup::new(true);
    let start = Instant::now();
    let file = s
        .sources
        .projects()
        .join("new-project")
        .join("sub")
        .join("s2.jsonl");
    append(&file, &line("u4", "claude-haiku-5-5", 10));
    let (c, took) = s.timed(start);
    let ev = events(c);
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].usage.as_ref().unwrap().model, "claude-haiku-5-5");
    assert!(took < LIMIT);
}

#[test]
fn history_folder_created_later() {
    let s = Setup::new(false);
    let start = Instant::now();
    append(&s.file(), &line("u5", "claude-opus-5-5", 10));
    let (c, took) = s.timed(start);
    assert_eq!(events(c).len(), 1);
    assert!(took < LIMIT);
}

#[test]
fn limits_from_the_bridge_arrive_within_a_second() {
    let s = Setup::new(true);
    let path = s.sources.limits_file();
    let now = chrono::Utc::now().timestamp();
    let input = format!(
        r#"{{"rate_limits":{{"five_hour":{{"used_percentage":80,"resets_at":{}}},"seven_day":{{"used_percentage":45,"resets_at":{}}}}}}}"#,
        now + 3600,
        now + 86_400
    );
    // What the bridge does: merge and write atomically (rename).
    let start = Instant::now();
    statusline::update_limits_file(&path, &input, now).unwrap();
    let (c, took) = s.timed(start);
    match c {
        Change::Limits(Some(l)) => {
            assert_eq!(l.five_hour.unwrap().used_pct, 80.0);
            assert_eq!(l.seven_day.unwrap().used_pct, 45.0);
        }
        other => panic!("expected limits, got {other:?}"),
    }
    assert!(took < LIMIT, "took {took:?}");
    println!("limits.json: {took:?}");

    // The same content again (a status line refresh without news): nothing.
    statusline::update_limits_file(&path, &input, now).unwrap();
    assert!(s.next(Duration::from_millis(400)).is_none());

    // Our own files in the same folder: nothing.
    std::fs::write(s.sources.app_dir.join("settings.json"), b"{}").unwrap();
    std::fs::write(s.sources.app_dir.join("cache.json"), b"{}").unwrap();
    assert!(s.next(Duration::from_millis(400)).is_none());

    // A plain rewrite with new numbers.
    let file = LimitsFile {
        five_hour: Some(WindowFile {
            used_percentage: 12.0,
            resets_at: now + 3600,
        }),
        seven_day: None,
        updated_at: now + 1,
    };
    std::fs::write(&path, serde_json::to_vec(&file).unwrap()).unwrap();
    match s.next(LIMIT) {
        Some(Change::Limits(Some(l))) => assert_eq!(l.five_hour.unwrap().used_pct, 12.0),
        other => panic!("expected limits, got {other:?}"),
    }
}

#[test]
fn plan_follows_the_account_file() {
    let s = Setup::new(true);
    let path = &s.sources.account_file;
    let account = |kind: &str| format!(r#"{{"oauthAccount":{{"organizationType":"{kind}"}}}}"#);
    let expect = |want: &str| match s.next(LIMIT) {
        Some(Change::Plan(p)) => assert_eq!(p, want),
        other => panic!("expected {want:?}, got {other:?}"),
    };
    std::fs::write(path, account("claude_pro")).unwrap();
    expect("Pro plan");
    // Replaced with a rename.
    claude_usage::write_atomic(path, account("claude_max").as_bytes()).unwrap();
    expect("Max plan");
    // Same plan, half a file, another file next to it: nothing.
    std::fs::write(path, account("claude_max") + " ").unwrap();
    std::fs::write(path, "{").unwrap();
    std::fs::write(path.with_file_name("other.json"), "{}").unwrap();
    assert!(s.next(Duration::from_millis(400)).is_none());
    // Signed out.
    std::fs::write(path, "{}").unwrap();
    expect("");
}
