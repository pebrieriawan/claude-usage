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
//!   backup first). The limits then show as not connected at once, with a
//!   Connect button under the models; it and the menu's "Connect Claude
//!   Code" connect again without the screen, which only opens to say why it
//!   failed.
//! - `--demo` never writes: connecting only changes what shows.

use crate::{app, pill, prefs, AppWindow};
use claude_usage::settings::Settings;
use claude_usage::setup;
use slint::ComponentHandle;
use std::path::PathBuf;

/// Sets the screen up. `show`: open on it.
pub fn init(ui: &AppWindow, settings: &Settings, show: bool) {
    if prefs::persistent() {
        refresh(ui);
    }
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
    let weak = ui.as_weak();
    ui.on_connect_limits(move || {
        if let Some(ui) = weak.upgrade() {
            reconnect(&ui);
        }
    });
}

/// Reads Claude Code's settings file as it is now: the menu's label and the
/// limits follow it.
pub fn refresh(ui: &AppWindow) {
    if prefs::persistent() {
        show(ui, claude_settings().is_some_and(|p| setup::is_connected(&p)));
    }
}

fn show(ui: &AppWindow, connected: bool) {
    if ui.get_connected() == connected {
        return;
    }
    ui.set_connected(connected);
    app::with_app(|a| a.set_connected(connected));
    ui.invoke_replay();
}

/// The menu item.
pub fn toggle(ui: &AppWindow) {
    refresh(ui);
    if ui.get_connected() {
        disconnect(ui);
    } else {
        reconnect(ui);
    }
}

/// Connects without the screen; opens it only to say what went wrong.
fn reconnect(ui: &AppWindow) {
    if let Err(e) = install(ui) {
        ui.set_setup_startup(ui.get_launch_at_startup());
        ui.set_setup_error(e.into());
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

/// The screen's Connect.
fn connect(ui: &AppWindow) {
    match install(ui) {
        Ok(()) => finish(ui),
        Err(e) => ui.set_setup_error(e.into()),
    }
}

/// Makes the bridge Claude Code's status line.
fn install(ui: &AppWindow) -> Result<(), String> {
    if !prefs::persistent() {
        show(ui, true);
        return Ok(());
    }
    let file = claude_settings().ok_or("Claude Code's folder was not found.")?;
    let backups = backup_dir().ok_or("The app folder was not found.")?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bridge = setup::bridge_next_to(&exe);
    setup::connect(&file, &backups, &bridge, chrono::Local::now(), |previous| {
        prefs::try_update(|s| s.previous_status_line = previous)
    })
    .map_err(|e| e.to_string())?;
    refresh(ui);
    Ok(())
}

fn disconnect(ui: &AppWindow) {
    if !prefs::persistent() {
        show(ui, false);
        return;
    }
    let _ = disconnect_files();
    refresh(ui);
}

/// Disconnect, for the menu and for `--disconnect` (the uninstaller): a
/// backup of Claude Code's `settings.json`, then the old status line back
/// (or none, if there was none), and it is forgotten in ours. Nothing
/// happens if the status line is not this widget's bridge. `Ok(true)`: the
/// file changed.
pub fn disconnect_files() -> Result<bool, String> {
    let file = claude_settings().ok_or("Claude Code's folder was not found.")?;
    let backups = backup_dir().ok_or("The app folder was not found.")?;
    let previous = prefs::get().previous_status_line;
    let done = setup::disconnect(&file, &backups, previous.as_ref(), chrono::Local::now())
        .map_err(|e| e.to_string())?;
    if done.changed {
        prefs::update(|s| s.previous_status_line = None);
    }
    Ok(done.changed)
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
    app::with_app(app::App::wake);
    ui.invoke_replay();
}
