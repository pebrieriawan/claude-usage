//! File watcher: brings new data to the widget as soon as it is written.
//!
//! One background thread owns the JSONL reader. It watches:
//! - `<claude dir>\projects`, recursively: lines appended to a `*.jsonl`
//!   file are read from the byte offset already reached (`JsonlReader`), so
//!   only the new lines are parsed;
//! - the app folder, for `limits.json` (written by the status line bridge
//!   with a rename, so the folder is watched, not the file);
//! - Claude Code's `.claude.json`, for the plan's name. Only that file: other
//!   changes next to it (the home folder) do not wake the thread.
//!
//! The watches are set up before the history is first read, so nothing
//! written in between is missed. Writes come in bursts (one response is
//! several lines), so changes are gathered until the files are quiet for
//! `QUIET`, at most `MAX_GATHER`, then handed over in one go.
//!
//! Waiting costs nothing: the thread blocks on a channel, and the
//! operating system's change notification (ReadDirectoryChangesW on
//! Windows) wakes it. There is no polling.

use crate::collector::jsonl::{JsonlReader, UsageEvent};
use crate::collector::limits::{self, Limits, LimitsFile};
use crate::collector::plan;
use crate::store::UsageStore;
use notify::{Event, RecursiveMode, Watcher as _};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

/// A burst of writes is over after this long without another.
pub const QUIET: Duration = Duration::from_millis(40);
/// Longest wait for a burst to end before its changes are handed over.
pub const MAX_GATHER: Duration = Duration::from_millis(200);

/// What changed, for the UI thread.
#[derive(Debug)]
pub enum Change {
    /// `limits.json` as it is now (`None`: missing or unreadable). Sent once
    /// when the watch starts, then on every change of its content.
    Limits(Option<Limits>),
    /// The plan's name for the footer, when it is not what was sent last
    /// (empty at first).
    Plan(String),
    /// The history, read once after the watches are set up.
    Store(UsageStore),
    /// Lines appended to the history since the last change.
    Events {
        events: Vec<UsageEvent>,
        /// Newest modification time of the files read, to measure how long
        /// a line took to reach the window.
        written: Option<SystemTime>,
    },
}

/// Folders to watch.
#[derive(Debug, Clone)]
pub struct Sources {
    /// Claude Code's folder; its `projects` subfolder holds the history.
    pub claude_dir: PathBuf,
    /// The app's folder, where the bridge writes `limits.json`.
    pub app_dir: PathBuf,
    /// Claude Code's `.claude.json`.
    pub account_file: PathBuf,
}

impl Sources {
    /// The real folders (`CLAUDE_CONFIG_DIR` and `CLAUDE_USAGE_DIR` apply).
    pub fn from_env() -> Option<Sources> {
        Some(Sources {
            claude_dir: crate::claude_dir()?,
            app_dir: crate::app_dir()?,
            account_file: crate::account_file()?,
        })
    }

    pub fn projects(&self) -> PathBuf {
        self.claude_dir.join("projects")
    }

    pub fn limits_file(&self) -> PathBuf {
        self.app_dir.join(limits::FILE_NAME)
    }
}

/// Starts the watcher thread. `load` reads the history once (with the
/// reader the watcher keeps using) after the watches are set up; `sink`
/// gets every `Change`, on the watcher thread. The thread runs until the
/// process ends.
pub fn spawn<L, S>(sources: Sources, load: L, sink: S) -> std::io::Result<()>
where
    L: FnOnce(&mut JsonlReader) -> UsageStore + Send + 'static,
    S: FnMut(Change) + Send + 'static,
{
    std::thread::Builder::new()
        .name("watcher".into())
        .spawn(move || run(sources, load, sink))
        .map(|_| ())
}

/// Paths and flags gathered from one burst of notifications.
#[derive(Default)]
struct Batch {
    jsonl: BTreeSet<PathBuf>,
    limits: bool,
    plan: bool,
    /// Events were lost (buffer overflow) or a watch failed: read everything
    /// again from the offsets reached.
    rescan: bool,
    /// The `projects` folder appeared while only Claude's folder was watched.
    projects_appeared: bool,
}

impl Batch {
    fn add(&mut self, sources: &Sources, projects: &Path, ev: notify::Result<Event>) {
        let ev = match ev {
            Ok(ev) => ev,
            Err(_) => {
                self.rescan = true;
                return;
            }
        };
        if ev.need_rescan() {
            self.rescan = true;
        }
        for path in &ev.paths {
            if path.extension().is_some_and(|e| e == "jsonl") && path.starts_with(projects) {
                self.jsonl.insert(path.clone());
            } else if path.file_name().is_some_and(|n| n == limits::FILE_NAME)
                && path.parent() == Some(sources.app_dir.as_path())
            {
                self.limits = true;
            } else if path.file_name() == sources.account_file.file_name() {
                self.plan = true;
            } else if path == projects {
                self.projects_appeared = true;
            }
        }
    }
}

fn run<L, S>(sources: Sources, load: L, mut sink: S)
where
    L: FnOnce(&mut JsonlReader) -> UsageStore,
    S: FnMut(Change),
{
    let projects = sources.projects();
    let (tx, rx) = mpsc::channel::<notify::Result<Event>>();
    let mut watcher = notify::recommended_watcher(tx).ok();

    // The app folder is ours: create it so limits.json can be watched
    // before the bridge first writes it.
    let _ = std::fs::create_dir_all(&sources.app_dir);
    let mut watching_projects = false;
    if let Some(w) = watcher.as_mut() {
        let _ = w.watch(&sources.app_dir, RecursiveMode::NonRecursive);
        // Fails when Claude Code never ran: then no plan until the next start.
        let _ = w.watch(&sources.account_file, RecursiveMode::NonRecursive);
        watching_projects = w.watch(&projects, RecursiveMode::Recursive).is_ok();
        if !watching_projects {
            // No history yet: wait for Claude Code to create the folder.
            let _ = w.watch(&sources.claude_dir, RecursiveMode::NonRecursive);
        }
    }

    let limits_path = sources.limits_file();
    let mut last_limits = limits::read_file(&limits_path);
    sink(Change::Limits(last_limits.and_then(|l| l.to_limits())));

    // A file caught half-written keeps the last plan.
    let mut last_plan = String::new();
    let account_file = sources.account_file.clone();
    let mut new_plan = move || {
        let now = plan::read(&account_file).filter(|p| *p != last_plan)?;
        last_plan.clone_from(&now);
        Some(now)
    };
    if let Some(p) = new_plan() {
        sink(Change::Plan(p));
    }

    let mut reader = JsonlReader::new();
    sink(Change::Store(load(&mut reader)));

    // Without a watcher (should not happen on Windows) the data stays as
    // first read.
    if watcher.is_none() {
        return;
    }

    loop {
        let Ok(first) = rx.recv() else { return };
        let mut batch = Batch::default();
        batch.add(&sources, &projects, first);
        let started = Instant::now();
        loop {
            let left = MAX_GATHER.saturating_sub(started.elapsed());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(QUIET.min(left)) {
                Ok(ev) => batch.add(&sources, &projects, ev),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }

        if batch.projects_appeared && !watching_projects {
            if let Some(w) = watcher.as_mut() {
                watching_projects = w.watch(&projects, RecursiveMode::Recursive).is_ok();
                if watching_projects {
                    let _ = w.unwatch(&sources.claude_dir);
                    batch.rescan = true;
                }
            }
        }

        let (events, written) = if batch.rescan {
            batch.limits = true;
            batch.plan = true;
            let mut files = Vec::new();
            collect_files(&projects, &mut files);
            (reader.scan_dir(&projects), newest(&files))
        } else {
            let mut events = Vec::new();
            for path in &batch.jsonl {
                // A file that was deleted or is locked for a moment: skipped;
                // its next change reads it from the same offset.
                if let Ok(mut new) = reader.read_file(path) {
                    events.append(&mut new);
                }
            }
            let files: Vec<PathBuf> = batch.jsonl.into_iter().collect();
            (events, newest(&files))
        };
        if !events.is_empty() {
            sink(Change::Events { events, written });
        }

        if batch.plan {
            if let Some(p) = new_plan() {
                sink(Change::Plan(p));
            }
        }

        if batch.limits {
            // A file caught half-written (not by the bridge, which renames)
            // keeps the last good data; its next write is read again.
            let now = match limits::read_file(&limits_path) {
                None if limits_path.exists() => last_limits,
                read => read,
            };
            if now != last_limits {
                last_limits = now;
                sink(Change::Limits(now.and_then(|l: LimitsFile| l.to_limits())));
            }
        }
    }
}

fn newest(files: &[PathBuf]) -> Option<SystemTime> {
    files
        .iter()
        .filter_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
        .max()
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(t) if t.is_dir() => collect_files(&path, out),
            Ok(t) if t.is_file() && path.extension().is_some_and(|e| e == "jsonl") => {
                out.push(path)
            }
            _ => {}
        }
    }
}
