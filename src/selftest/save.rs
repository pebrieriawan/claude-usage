//! `--selftest save` (steps 73-78): when the choices reach `settings.json`.
//! Collapse and expand write them once nothing animates any more, not in
//! between; the waves under the pointer do not hold that back; after 5 s
//! they are written anyway; a new size's place waits for the charts; Close
//! to tray and the end of the Windows session write at once. Exit right
//! after a change: `steps` step 7 and `resume`.

use super::*;
use crate::{tray, wave, MenuAction};
use chrono::NaiveDate;
use claude_usage::settings::WidgetSize;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_ENDSESSION, WM_QUERYENDSESSION};

/// Channel `chart` and curve `linear` of `Clock.run()` (ui/theme.slint).
const CHART: i32 = 8;
const LINEAR: i32 = 4;

/// A change nobody sees: the night of the last late-night message.
fn night(day: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(2001, 1, day)
}

fn mark_night(day: u32) {
    prefs::update_soon(|s| s.late_night = night(day));
}

fn night_saved(day: u32) -> bool {
    saved().late_night == night(day)
}

/// Sends a message of the session's end to one of the widget's own windows.
fn session_message(win: &slint::Window, msg: u32, wparam: usize) -> isize {
    let Some(hwnd) = crate::window::hwnd(win) else {
        check(false, "no window handle");
        return 0;
    };
    unsafe { SendMessageW(hwnd, msg, Some(WPARAM(wparam)), Some(LPARAM(0))).0 }
}

pub fn run() {
    let before = Rc::new(Cell::new(None));
    let (b1, b2) = (before.clone(), before);
    Script::new()
        // 73. Collapse and expand.
        .then(1500, || {
            begin(73, "Collapse and expand: written after the animation");
            let _ = prefs::record::take();
            double_click(ui().window(), EMPTY);
        })
        .then(200, || {
            check(pill::folded() && motion::running(), "not collapsing");
            check(!saved().collapsed && prefs::unsaved(), "collapse written while it animates");
        })
        .then(1300, || {
            check(!motion::running(), "still animating");
            check(saved().collapsed && saved().pill.is_some(), "collapse not written");
            written("collapse");
            click(pill_window().window(), PILL);
        })
        // Where the old 600 ms timer wrote: the charts still replay.
        .then(600, || {
            check(motion::running(), "the charts do not replay");
            check(saved().collapsed && prefs::unsaved(), "expand written while the charts replay");
        })
        .then(1400, || {
            check(!motion::running(), "still animating");
            check(!saved().collapsed && !prefs::unsaved(), "expand not written");
            written("expand");
        })
        // 74. The waves under the pointer never stop: they are no animation
        // to wait for.
        .then(300, || {
            begin(74, "Waves under the pointer do not hold it back");
            double_click(ui().window(), EMPTY);
        })
        .then(1500, || {
            let _ = prefs::record::take();
            click(pill_window().window(), PILL);
        })
        .then(1300, || hover(ui().window(), EMPTY))
        .then(1200, || {
            note(format!("waves {}, frame timer {}", wave::running(), motion::running()));
            check(wave::running(), "the waves stand still under the pointer");
            check(!motion::running(), "the frame timer still runs");
            check(!saved().collapsed && !prefs::unsaved(), "not written while the waves move");
            written("expand, pointer on a card");
            leave(ui().window());
        })
        // 75. An animation longer than 5 s: written anyway, at 5 s.
        .then(300, || {
            begin(75, "At most 5 s");
            let _ = prefs::record::take();
            ui().global::<Clock>().invoke_run(CHART, 0.0, 1.0, 8000, 0, LINEAR);
            mark_night(1);
        })
        .then(4600, || {
            check(motion::running(), "the long animation ended early");
            check(!night_saved(1), "written before 5 s while it animates");
        })
        .then(800, || {
            check(motion::running(), "the long animation ended early");
            check(night_saved(1) && !prefs::unsaved(), "not written after 5 s");
            let w = prefs::record::take();
            note(format!("{} writes, animating: {:?}", w.len(), w.iter().map(|w| w.1).collect::<Vec<_>>()));
            check(w.len() == 1, "not written once");
            ui().invoke_finish_charts();
        })
        // 76. A new size: its place is written after the charts replayed.
        .then(500, move || {
            begin(76, "A new size's place waits for the charts");
            b1.set(saved().window);
            let _ = prefs::record::take();
            crate::choose_size(&ui(), WidgetSize::Compact);
        })
        .then(700, move || {
            // `reshape` took the place at 400 ms.
            check(motion::running(), "the charts do not replay");
            check(saved().window == b2.get() && prefs::unsaved(), "place written while the charts replay");
        })
        .then(1300, || {
            let p = ui().window().position();
            let kept = saved().window;
            note(format!("Compact at {p:?}, saved {kept:?}"));
            check(kept == Some(settings::Position { x: p.x, y: p.y }), "place not written");
            check(saved().size == WidgetSize::Compact, "size not written");
            written("Compact");
            crate::choose_size(&ui(), WidgetSize::Standard);
        })
        // 77. Close to tray.
        .then(2000, || {
            begin(77, "Close to tray writes at once");
            check(!prefs::unsaved(), "Standard not written yet");
            mark_night(2);
            crate::menu_action(&ui(), MenuAction::CloseToTray);
            check(!ui().window().is_visible(), "not in the tray");
            check(night_saved(2) && !prefs::unsaved(), "not written at Close to tray");
            crate::on_tray(tray::Action::Show);
        })
        // 78. Windows ends the session: both windows hear it.
        .then(800, || {
            begin(78, "Sign-out, restart, shut down");
            mark_night(3);
            let ok = session_message(ui().window(), WM_QUERYENDSESSION, 0);
            check(ok != 0, "the widget refuses to end the session");
            check(night_saved(3) && !prefs::unsaved(), "not written at WM_QUERYENDSESSION");
            mark_night(4);
            session_message(ui().window(), WM_ENDSESSION, 0);
            check(!night_saved(4), "written although the session goes on");
            session_message(ui().window(), WM_ENDSESSION, 1);
            check(night_saved(4) && !prefs::unsaved(), "not written at WM_ENDSESSION");
            mark_night(5);
            session_message(pill_window().window(), WM_ENDSESSION, 1);
            check(night_saved(5) && !prefs::unsaved(), "not written at the pill's WM_ENDSESSION");
            check(ui().window().is_visible(), "the widget closed");
        })
        .then(300, finish)
        .play();
}
