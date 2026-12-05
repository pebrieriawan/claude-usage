//! The user's choices while the widget runs, saved to `settings.json` on every
//! change. UI thread only.

use claude_usage::settings::{self, Settings};
use claude_usage::startup::{self, RunEntry};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How often `update_soon` looks whether the animations have ended.
const LOOK: Duration = Duration::from_millis(100);
/// Looks in a row with nothing animating: the gap before an animation's
/// first frame (a window still being shown) is no rest.
const AT_REST: u32 = 2;
/// Written by then even if something still animates.
const LONGEST: Duration = Duration::from_secs(5);

struct Prefs {
    settings: Settings,
    /// `None` in `--demo`: nothing is saved.
    path: Option<PathBuf>,
    /// Changed by `update_soon`, not written yet.
    unsaved: bool,
}

/// Waits for the animations to end before `update_soon` writes.
struct Wait {
    timer: slint::Timer,
    /// The first change not written yet.
    since: Cell<Option<Instant>>,
    /// Looks in a row that found nothing animating.
    rest: Cell<u32>,
}

thread_local! {
    static PREFS: RefCell<Option<Prefs>> = const { RefCell::new(None) };
    static WAIT: Wait = Wait {
        timer: slint::Timer::default(),
        since: Cell::new(None),
        rest: Cell::new(0),
    };
}

/// `--selftest`: each write of the file, and whether an animation was
/// running then.
#[cfg(feature = "selftest")]
pub mod record {
    use std::cell::RefCell;
    use std::time::Instant;

    thread_local! {
        static WRITES: RefCell<Vec<(Instant, bool)>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn wrote() {
        WRITES.with(|w| w.borrow_mut().push((Instant::now(), crate::motion::running())));
    }

    /// The writes since the last call.
    pub fn take() -> Vec<(Instant, bool)> {
        WRITES.with(|w| std::mem::take(&mut *w.borrow_mut()))
    }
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

/// Like `update`, but writes the file once nothing animates any more:
/// writing takes several milliseconds, which a frame would wait for. The
/// waves of the tank view have their own timer and do not count (under the
/// pointer they never stop). After `LONGEST` it is written anyway. Exit,
/// Close to tray and the end of the Windows session write it at once
/// (`flush`).
pub fn update_soon(f: impl FnOnce(&mut Settings)) {
    let unsaved = PREFS.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return false };
        let before = p.settings.clone();
        f(&mut p.settings);
        p.unsaved |= p.settings != before;
        p.unsaved && p.path.is_some()
    });
    if unsaved {
        wait_for_rest();
    }
}

fn wait_for_rest() {
    WAIT.with(|w| {
        w.rest.set(0);
        if w.since.get().is_none() {
            w.since.set(Some(Instant::now()));
        }
        if !w.timer.running() {
            w.timer.start(slint::TimerMode::Repeated, LOOK, look);
        }
    });
}

/// One look of `update_soon`'s timer.
fn look() {
    let due = WAIT.with(|w| {
        let rest = if crate::motion::running() { 0 } else { w.rest.get() + 1 };
        w.rest.set(rest);
        rest >= AT_REST || w.since.get().is_some_and(|t| t.elapsed() >= LONGEST)
    });
    if due {
        flush();
    }
}

/// Writes what `update_soon` changed, now.
pub fn flush() {
    WAIT.with(|w| {
        w.timer.stop();
        w.since.set(None);
        w.rest.set(0);
    });
    // Not inside another change (a message Windows sends while one runs):
    // that one writes it.
    if PREFS.with(|p| p.try_borrow_mut().is_ok()) {
        update(|_| {});
    }
}

/// Whether a change of `update_soon` is not written yet.
#[cfg(feature = "selftest")]
pub fn unsaved() -> bool {
    PREFS.with(|p| p.borrow().as_ref().is_some_and(|p| p.unsaved))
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
        #[cfg(feature = "selftest")]
        if p.path.is_some() {
            record::wrote();
        }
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
