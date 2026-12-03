//! The Connect screen and the menu's Connect / Disconnect.
//! UI thread only. The file work is in `claude_usage::setup`.
//!
//! - First run (`setup_done` not set in `settings.json`): the main window
//!   opens on the Connect screen, even if it was left collapsed, and the Run
//!   entry is left alone.
//! - Connect: backup of Claude Code's `settings.json`, the old status line
//!   stored in ours, then the bridge as the status line. On an error nothing
//!   is changed and the screen says why.
//! - Connect or Skip ends the setup: `setup_done`, and the Run entry as the
//!   screen's "Launch at startup" box says.
//! - Menu: "Disconnect Claude Code" puts the old status line back (with a
//!   backup first); "Connect Claude Code" opens the screen again.
//! - `--demo` never writes: Connect only closes the screen.

use crate::{pill, prefs, AppWindow};
use claude_usage::settings::Settings;
use claude_usage::setup;
use slint::ComponentHandle;
use std::path::PathBuf;

/// Sets the screen up. `show`: open on it.
pub fn init(ui: &AppWindow, settings: &Settings, show: bool) {
    refresh(ui);
    ui.set_setup_startup(settings.launch_at_startup);
    ui.set_setup_error("".into());
    ui.set_setup(show);

    let weak = ui.as_weak();
    ui.on_setup_connect(move || {
        if let Some(ui) = weak.upgrade() {
            connect(&ui);
        }
    });
    let weak = ui.as_weak();
    ui.on_setup_skip(move || {
        if let Some(ui) = weak.upgrade() {
            finish(&ui);
        }
    });
}

/// Updates the menu's Connect / Disconnect from the file as it is now.
pub fn refresh(ui: &AppWindow) {
    let connected = prefs::persistent()
        && claude_settings().is_some_and(|p| setup::is_connected(&p));
    ui.set_connected(connected);
}

/// The menu item.
pub fn toggle(ui: &AppWindow) {
    refresh(ui);
    if ui.get_connected() {
        disconnect(ui);
    } else {
        ui.set_setup_startup(ui.get_launch_at_startup());
        ui.set_setup_error("".into());
        ui.set_setup(true);
    }
}

/// Claude Code's `settings.json`. In a self-test only one inside
/// `target/selftest`: the real file is never written by a test.
fn claude_settings() -> Option<PathBuf> {
    let path = setup::claude_settings_path()?;
    #[cfg(feature = "selftest")]
    if crate::selftest_active() && !path.starts_with(crate::selftest::dir()) {
        return None;
    }
    Some(path)
}

fn backup_dir() -> Option<PathBuf> {
    claude_usage::app_dir().map(|d| d.join(setup::BACKUP_DIR))
}

fn connect(ui: &AppWindow) {
    if !prefs::persistent() {
        finish(ui);
        return;
    }
    let result = (|| -> Result<setup::Done, String> {
        let file = claude_settings().ok_or("Claude Code's folder was not found.")?;
        let backups = backup_dir().ok_or("The app folder was not found.")?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let bridge = setup::bridge_next_to(&exe);
        setup::connect(&file, &backups, &bridge, chrono::Local::now(), |previous| {
            prefs::try_update(|s| s.previous_status_line = previous)
        })
        .map_err(|e| e.to_string())
    })();
    match result {
        Ok(_) => {
            refresh(ui);
            finish(ui);
        }
        Err(e) => ui.set_setup_error(e.into()),
    }
}

fn disconnect(ui: &AppWindow) {
    if !prefs::persistent() {
        return;
    }
    let (Some(file), Some(backups)) = (claude_settings(), backup_dir()) else {
        return;
    };
    let previous = prefs::get().previous_status_line;
    if let Ok(done) = setup::disconnect(&file, &backups, previous.as_ref(), chrono::Local::now()) {
        if done.changed {
            prefs::update(|s| s.previous_status_line = None);
        }
    }
    refresh(ui);
}

/// Connect or Skip: the setup is over.
fn finish(ui: &AppWindow) {
    let wanted = ui.get_setup_startup();
    // The menu's label tells the truth if the registry refuses.
    let launch = if prefs::apply_startup(wanted).is_ok() {
        wanted
    } else {
        prefs::startup_registered()
    };
    let unfolded = !pill::folded();
    prefs::update(|s| {
        s.setup_done = true;
        s.launch_at_startup = launch;
        if unfolded {
            s.collapsed = false;
        }
    });
    ui.set_launch_at_startup(launch);
    ui.set_setup_error("".into());
    ui.set_setup(false);
    ui.invoke_replay();
}
