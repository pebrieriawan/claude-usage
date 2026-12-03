//! The user's choices while the widget runs, saved to `settings.json` on every
//! change. UI thread only.

use claude_usage::settings::{self, Settings};
use claude_usage::startup;
use std::cell::RefCell;
use std::path::PathBuf;

struct Prefs {
    settings: Settings,
    /// `None` in `--demo`: nothing is saved.
    path: Option<PathBuf>,
}

thread_local! {
    static PREFS: RefCell<Option<Prefs>> = const { RefCell::new(None) };
}

/// Reads `settings.json`. `demo`: defaults, never saved. Also returns
/// whether the file existed.
pub fn load(demo: bool) -> (Settings, bool) {
    let path = if demo {
        None
    } else {
        claude_usage::app_dir().map(|d| d.join(settings::FILE_NAME))
    };
    let loaded = path.as_deref().and_then(Settings::load);
    let existed = loaded.is_some();
    let settings = loaded.unwrap_or_default();
    PREFS.with(|p| {
        *p.borrow_mut() = Some(Prefs {
            settings: settings.clone(),
            path,
        })
    });
    (settings, existed)
}

/// Whether choices are saved (not `--demo`).
pub fn persistent() -> bool {
    PREFS.with(|p| p.borrow().as_ref().is_some_and(|p| p.path.is_some()))
}

/// Changes the choices and saves them if anything changed.
pub fn update(f: impl FnOnce(&mut Settings)) {
    PREFS.with(|p| {
        let mut p = p.borrow_mut();
        let Some(p) = p.as_mut() else { return };
        let before = p.settings.clone();
        f(&mut p.settings);
        if p.settings == before {
            return;
        }
        if let Some(path) = &p.path {
            // Not saved: the choice still applies until the widget closes.
            let _ = p.settings.save(path);
        }
    });
}

/// Writes or removes the Run entry. Not in `--demo` or `--selftest`.
pub fn apply_startup(enabled: bool) -> std::io::Result<()> {
    if !persistent() || crate::selftest_active() {
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    startup::set(enabled, &exe)
}
