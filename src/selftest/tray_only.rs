//! `--selftest tray` (steps 83-92): tray only, and the command line
//! modes the installer and the uninstaller run.
//!
//! - 83: the panel and the pill are owned by the hidden owner and are tool
//!   windows (no taskbar button, not in Alt+Tab), also after winit set
//!   their style again (always on top, shown, hidden).
//! - 84-86: the tray's click hides the pill or the panel and brings back
//!   the same one at the same place; "Show widget" keeps the pill a pill.
//!   The tray's handler is called as the tray icon calls it (no OS input).
//! - 87: a second start of the exe shows the hidden widget.
//! - 88-91: a second widget, started as a child process on its own made-up
//!   folders in `target/selftest/tray`: `--quit` ends it after it saved,
//!   `--disconnect` refuses while it runs and then does the menu's
//!   Disconnect, `--forget-startup` removes only a Run entry (test key) for
//!   its own folder, `--quit` tells a widget older than 1.0 apart.
//! - 92: the real files and Run entry did not change.

use super::*;
use crate::{instance, tray, MenuAction};
use std::process::{Child, Command};

thread_local! {
    /// The second widget.
    static WIDGET: RefCell<Option<Child>> = const { RefCell::new(None) };
    /// A command line run (`--quit`, `--disconnect`, ...).
    static RUN: RefCell<Option<Child>> = const { RefCell::new(None) };
    /// Its exit code, once ended.
    static CODE: Cell<Option<i32>> = const { Cell::new(None) };
    static OLD: Cell<Option<isize>> = const { Cell::new(None) };
}

fn base() -> PathBuf {
    dir().join("tray")
}

fn child_app() -> PathBuf {
    base().join("appdir")
}

fn child_claude_file() -> PathBuf {
    base().join("claude").join("settings.json")
}

fn child_settings() -> Settings {
    Settings::load(&child_app().join(settings::FILE_NAME)).unwrap_or_default()
}

fn child_backups() -> usize {
    std::fs::read_dir(child_app().join(claude_setup::BACKUP_DIR)).map_or(0, |d| d.count())
}

/// The status line the made-up Claude Code had before Connect.
fn old_line() -> serde_json::Value {
    serde_json::json!({"type": "command", "command": "echo before"})
}

fn status_line() -> Option<serde_json::Value> {
    let text = std::fs::read_to_string(child_claude_file()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v.get("statusLine").cloned()
}

/// Folders of the second widget: set up, connected to the bridge, the old
/// status line stored, Launch at startup on (its Run entry, in the test
/// key, tells that it started).
fn prepare_child() -> bool {
    let _ = std::fs::remove_dir_all(base());
    if std::fs::create_dir_all(child_app()).is_err() {
        return false;
    }
    let s = Settings {
        setup_done: true,
        launch_at_startup: true,
        previous_status_line: Some(old_line()),
        ..Default::default()
    };
    s.save(&child_app().join(settings::FILE_NAME)).is_ok()
        && write_connected(child_claude_file().parent().unwrap_or(&base())).is_some()
}

/// This exe with the second widget's folders.
fn command(args: &[&str], app: &Path) -> Command {
    let mut c = Command::new(this_exe());
    c.args(args)
        .env("CLAUDE_USAGE_DIR", app)
        .env("CLAUDE_CONFIG_DIR", base().join("claude"));
    c
}

/// Starts this exe with `args` (waited for with `ended`).
fn start(args: &[&str], app: &Path) {
    CODE.with(|c| c.set(None));
    note(format!("run: claude-usage.exe {}", args.join(" ")));
    match command(args, app).spawn() {
        Ok(child) => RUN.with(|r| *r.borrow_mut() = Some(child)),
        Err(e) => check(false, format!("could not start {args:?}: {e}")),
    }
}

/// Whether the last `start` ended; keeps its exit code.
fn ended() -> bool {
    RUN.with(|r| {
        let mut r = r.borrow_mut();
        let Some(child) = r.as_mut() else { return true };
        match child.try_wait() {
            Ok(Some(status)) => {
                CODE.with(|c| c.set(status.code()));
                *r = None;
                true
            }
            Ok(None) => false,
            Err(_) => true,
        }
    })
}

/// After `ended`: the exit code was `want`. A run still going is killed.
fn exit_code(t: Option<Duration>, want: i32, what: &str) {
    if t.is_none() {
        RUN.with(|r| {
            if let Some(c) = r.borrow_mut().as_mut() {
                let _ = c.kill();
            }
        });
        check(false, format!("{what}: still running (killed)"));
        return;
    }
    let code = CODE.with(|c| c.get());
    note(format!("{what}: exit code {code:?} after {:.0} ms", t.map_or(0.0, ms)));
    check(code == Some(want), format!("{what}: exit code {code:?}, not {want}"));
}

fn widget_ended() -> bool {
    WIDGET.with(|w| {
        w.borrow_mut()
            .as_mut()
            .is_none_or(|c| matches!(c.try_wait(), Ok(Some(_))))
    })
}

/// Owned by the hidden owner, a tool window, no `WS_EX_APPWINDOW`.
fn style(what: &str, win: &slint::Window) {
    match crate::window::tray_style(win) {
        Some((tool, app, owned)) => {
            note(format!("{what}: owned {owned}, tool window {tool}, WS_EX_APPWINDOW {app}"));
            check(owned && tool && !app, format!("{what}: would show on the taskbar or in Alt+Tab"));
        }
        None => check(false, format!("{what}: no window handle")),
    }
}

fn shown() -> bool {
    pill::widget_shown(&ui())
}

fn at(p: PhysicalPosition) -> Option<settings::Position> {
    Some(settings::Position { x: p.x, y: p.y })
}

pub fn run() {
    let pill_at = Rc::new(Cell::new(PhysicalPosition::new(0, 0)));
    let main_at = Rc::new(Cell::new(PhysicalPosition::new(0, 0)));
    let (p1, p2) = (pill_at.clone(), pill_at);
    let (m1, m2) = (main_at.clone(), main_at);
    Script::new()
        // 83. Off the taskbar, out of Alt+Tab.
        .then(1500, || {
            begin(83, "Tray only: no taskbar button, not in Alt+Tab");
            style("panel", ui().window());
            crate::menu_action(&ui(), MenuAction::TogglePin);
            style("panel, always on top switched", ui().window());
            crate::menu_action(&ui(), MenuAction::TogglePin);
            style("panel, always on top back", ui().window());
            pill::collapse(&ui());
        })
        .then(1500, || {
            let ui = ui();
            check(pill::folded() && pill_window().window().is_visible(), "not collapsed");
            check(!ui.window().is_visible(), "the panel still shows");
            style("pill", pill_window().window());
        })
        // 84. The pill hides and comes back where it was.
        .then(300, move || {
            begin(84, "Tray click hides the pill and brings it back");
            p1.set(pill_window().window().position());
            crate::on_tray(tray::Action::Toggle);
            check(!shown(), "the widget still shows");
            check(saved().collapsed, "collapse not saved");
            check(saved().pill == at(p1.get()), "the pill's place not saved");
            check(!prefs::unsaved(), "not written at once");
        })
        .then(600, || crate::on_tray(tray::Action::Toggle))
        .then(800, move || {
            let p = pill_window();
            check(pill::folded() && p.window().is_visible(), "the pill did not come back");
            check(!ui().window().is_visible(), "the panel came instead");
            note(format!("pill at {:?}, before {:?}", p.window().position(), p2.get()));
            check(p.window().position() == p2.get(), "the pill moved");
            style("pill, shown again", p.window());
        })
        // 85. "Show widget" keeps the pill.
        .then(300, || {
            begin(85, "Show widget: the pill stays a pill");
            crate::on_tray(tray::Action::Show);
            check(pill::folded() && pill_window().window().is_visible(), "the pill went");
            check(!ui().window().is_visible(), "the panel opened");
            crate::on_tray(tray::Action::Toggle);
            check(!shown(), "not hidden");
        })
        .then(600, || crate::on_tray(tray::Action::Show))
        .then(800, || {
            check(pill::folded() && pill_window().window().is_visible(), "Show widget did not bring the pill");
            check(!ui().window().is_visible(), "Show widget opened the panel");
            pill::expand(&ui());
        })
        // 86. The panel hides and comes back where it was.
        .then(1500, move || {
            begin(86, "Tray click hides the panel and brings it back");
            let ui = ui();
            check(!pill::folded() && ui.window().is_visible(), "not expanded");
            m1.set(ui.window().position());
            crate::on_tray(tray::Action::Toggle);
            check(!shown(), "the widget still shows");
            check(saved().window == at(m1.get()) && !saved().collapsed, "the panel's place not saved");
        })
        .then(600, || crate::on_tray(tray::Action::Toggle))
        .then(800, move || {
            let ui = ui();
            check(ui.window().is_visible() && !pill::folded(), "the panel did not come back");
            check(!pill_window().window().is_visible(), "the pill came too");
            check(ui.window().position() == m2.get(), "the panel moved");
            style("panel, shown again", ui.window());
            snap("86-shown", ui.window());
        })
        // 87. A second start shows the hidden widget.
        .then(300, || {
            begin(87, "Second start shows the hidden widget");
            crate::on_tray(tray::Action::Toggle);
            check(!shown(), "not hidden");
            mark();
            let app = dir().join("appdir");
            start(&[], &app);
        })
        .until(5000, || ui().window().is_visible(), |t| match t {
            Some(d) => note(format!("shown {:.0} ms after the second start", ms(d))),
            None => check(false, "the hidden widget did not show"),
        })
        .until(5000, ended, |t| exit_code(t, 0, "second start"))
        // 88. --quit: the second widget saves and ends.
        .then(300, || {
            begin(88, "--quit ends a running widget, after it saved");
            check(prepare_child(), "could not write the second widget's folders");
            check(test_entry().current().is_none(), "a Run entry in the test key already");
            match command(&[], &child_app()).spawn() {
                Ok(c) => WIDGET.with(|w| *w.borrow_mut() = Some(c)),
                Err(e) => check(false, format!("could not start the second widget: {e}")),
            }
        })
        // It writes its Run entry (test key) once it has the app folder.
        .until(10_000, || test_entry().current().is_some(), |t| match t {
            Some(d) => note(format!("second widget started in {:.0} ms", ms(d))),
            None => check(false, "the second widget did not start"),
        })
        .then(1500, || {
            check(child_settings().window.is_none(), "the second widget saved its place early");
            start(&["--disconnect"], &child_app());
        })
        .until(5000, ended, |t| {
            exit_code(t, 2, "--disconnect while it runs");
            check(status_line() != Some(old_line()), "disconnected while the widget runs");
            check(child_backups() == 0, "a backup while the widget runs");
            mark();
            start(&["--quit"], &child_app());
        })
        .until(12_000, ended, |t| exit_code(t, 0, "--quit"))
        .until(3000, widget_ended, |t| {
            check(t.is_some(), "the second widget still runs");
            let s = child_settings();
            note(format!("saved at the end: window {:?}", s.window));
            check(s.window.is_some(), "the second widget did not save before it ended");
            start(&["--quit"], &child_app());
        })
        .until(5000, ended, |t| exit_code(t, 0, "--quit, nothing running"))
        // 89. --disconnect: the menu's Disconnect.
        .then(100, || {
            begin(89, "--disconnect, as the menu's Disconnect");
            start(&["--disconnect"], &child_app());
        })
        .until(5000, ended, |t| {
            exit_code(t, 0, "--disconnect");
            check(status_line() == Some(old_line()), "the old status line is not back");
            check(child_backups() == 1, format!("{} backups", child_backups()));
            check(child_settings().previous_status_line.is_none(), "the old line is still stored");
            start(&["--disconnect"], &child_app());
        })
        .until(5000, ended, |t| {
            exit_code(t, 0, "--disconnect again");
            check(status_line() == Some(old_line()), "changed again");
            check(child_backups() == 1, "a backup although nothing changed");
        })
        // 90. --forget-startup: only an entry for its own folder.
        .then(100, || {
            begin(90, "--forget-startup removes only an entry for its own folder");
            note(format!("entry: {}", test_entry().current().unwrap_or_default()));
            start(&["--forget-startup"], &child_app());
        })
        .until(5000, ended, |t| {
            exit_code(t, 0, "--forget-startup");
            check(test_entry().current().is_none(), "the entry for this folder is still there");
            let elsewhere = Path::new(r"D:\Elsewhere\claude-usage.exe");
            check(test_entry().set(true, elsewhere).is_ok(), "could not write the test entry");
            start(&["--forget-startup"], &child_app());
        })
        .until(5000, ended, |t| {
            exit_code(t, 0, "--forget-startup, entry elsewhere");
            note(format!("entry left: {}", test_entry().current().unwrap_or_default()));
            check(test_entry().current().is_some(), "an entry for another folder was removed");
            let _ = test_entry().set(false, Path::new(""));
        })
        // 91. A widget older than 1.0 does not know --quit.
        .then(100, || {
            begin(91, "--quit and a widget older than 1.0");
            let old = base().join("old");
            match instance::old_widget(&old) {
                Some(h) => OLD.with(|o| o.set(Some(h.0 as isize))),
                None => check(false, "could not stand in for an old widget"),
            }
            start(&["--quit"], &old);
        })
        .until(5000, ended, |t| {
            exit_code(t, 3, "--quit, old widget");
            if let Some(h) = OLD.with(|o| o.take()) {
                instance::end_old_widget(windows::Win32::Foundation::HANDLE(h as *mut _));
            }
        })
        // 92.
        .then(300, || {
            begin(92, "Real files untouched");
            WIDGET.with(|w| {
                if let Some(c) = w.borrow_mut().as_mut() {
                    if !matches!(c.try_wait(), Ok(Some(_))) {
                        let _ = c.kill();
                        check(false, "the second widget was still running (killed)");
                    }
                }
            });
            check_real_untouched();
            crate::on_tray(tray::Action::Show);
            finish();
        })
        .play();
}
