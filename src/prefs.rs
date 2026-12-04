//! The user's choices while the widget runs, saved to `settings.json` on every
//! change. UI thread only.

use claude_usage::settings::{self, Settings};
use claude_usage::startup::{self, RunEntry};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::Duration;

struct Prefs {
    settings: Settings,
    /// `None` in `--demo`: nothing is saved.
    path: Option<PathBuf>,
    /// Changed by `update_soon`, not written yet.
    unsaved: bool,
}

thread_local! {
    static PREFS: RefCell<Option<Prefs>> = const { RefCell::new(None) };
}

/// Reads `settings.json` (defaults when it does not exist yet). `demo`:
/// defaults, never saved.
pub fn load(demo: bool) -> Settings {
    let path = if demo {
        None
    } else {
        claude_usage::app_dir().map(|d| d.join(settings::FILE_NAME))
    };
    let settings = path.as_deref().and_then(Settings::load).unwrap_or_default();
    PREFS.with(|p| {
        *p.borrow_mut() = Some(Prefs {
            settings: settings.clone(),
            path,
            unsaved: false,
        })
    });
    settings
}

/// Whether choices are saved (not `--demo`).
pub fn persistent() -> bool {
    PREFS.with(|p| p.borrow().as_ref().is_some_and(|p| p.path.is_some()))
}

/// The choices now.
pub fn get() -> Settings {
    PREFS.with(|p| p.borrow().as_ref().map(|p| p.settings.clone()).unwrap_or_default())
}

/// Changes the choices and saves them if anything changed.
pub fn update(f: impl FnOnce(&mut Settings)) {
    // Not saved: the choice still applies until the widget closes.
    let _ = change(f, true);
}

/// Like `update`, but writes the file once the collapse or expand has ended:
/// that takes several milliseconds, which an animation would wait for.
pub fn update_soon(f: impl FnOnce(&mut Settings)) {
    PREFS.with(|p| {
        if let Some(p) = p.borrow_mut().as_mut() {
            let before = p.settings.clone();
            f(&mut p.settings);
            p.unsaved |= p.settings != before;
        }
    });
    slint::Timer::single_shot(Duration::from_millis(600), flush);
}

/// Writes what `update_soon` changed.
pub fn flush() {
    update(|_| {});
}

/// Like `update`, but tells whether the file was written; when it was not,
/// nothing changes in memory either.
pub fn try_update(f: impl FnOnce(&mut Settings)) -> std::io::Result<()> {
    change(f, false)
}

fn change(f: impl FnOnce(&mut Settings), keep_unsaved: bool) -> std::io::Result<()> {
    PREFS.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return Ok(()) };
        let mut next = p.settings.clone();
        f(&mut next);
        if next == p.settings && !p.unsaved {
            return Ok(());
        }
        let saved = match &p.path {
            Some(path) => next.save(path),
            None => Ok(()),
        };
        if saved.is_ok() || keep_unsaved {
            p.settings = next;
            p.unsaved = false;
        }
        saved
    })
}

/// The Run entry this process uses: the real one, or the test key named by
/// `CLAUDE_USAGE_RUN_KEY`. A self-test never gets the real one.
fn run_entry() -> Option<RunEntry> {
    let entry = RunEntry::from_env();
    if crate::selftest_active() && entry.key.eq_ignore_ascii_case(startup::RUN_KEY) {
        return None;
    }
    Some(entry)
}

/// Writes or removes the Run entry. Not in `--demo`.
pub fn apply_startup(enabled: bool) -> std::io::Result<()> {
    if !persistent() {
        return Ok(());
    }
    let Some(entry) = run_entry() else {
        return Ok(());
    };
    let exe = std::env::current_exe()?;
    entry.set(enabled, &exe)
}

/// Whether the Run entry exists now.
pub fn startup_registered() -> bool {
    persistent() && run_entry().is_some_and(|e| e.current().is_some())
}
