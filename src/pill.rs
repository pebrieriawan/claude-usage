//! Collapse to the pill and back. UI thread only.
//!
//! The pill is a second window, created once at start (`create`) and then
//! only shown and hidden; neither window is ever resized or moved while an
//! animation runs. Both animations are drawn inside the windows:
//!
//! - Collapse: the pill window is placed so the pill's top-right corner is
//!   the main window's, and shown; the main panel folds into its corner
//!   (380 ms) while the pill grows in 120 ms later (340 ms). Then the main
//!   window is hidden.
//! - Expand: the main window is placed so its top-right corner is the
//!   pill's, shown and unfolds while the pill shrinks away (340 ms). Then
//!   the pill window is hidden. The charts replay.

use crate::{motion, prefs, window, AppWindow, Clock, PillWindow, Theme};
use claude_usage::settings::Position;
use slint::{ComponentHandle, PhysicalPosition};
use std::cell::{Cell, RefCell};
use std::time::Duration;

/// Main window width in logical pixels (ui/app.slint).
const MAIN_WIDTH: f32 = 380.0;

thread_local! {
    static PILL: RefCell<Option<PillWindow>> = const { RefCell::new(None) };
    static FOLDED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn pill() -> Option<PillWindow> {
    PILL.with(|p| p.borrow().as_ref().map(|p| p.clone_strong()))
}

/// Whether the widget is collapsed to the pill.
pub fn folded() -> bool {
    FOLDED.with(|f| f.get())
}

/// Creates the pill window (hidden) and wires it up. Call once at start.
pub fn create(ui: &AppWindow) -> Result<(), slint::PlatformError> {
    let pill = PillWindow::new()?;
    motion::wire!(&pill);

    let weak = pill.as_weak();
    pill.on_start_drag(move |x, y| {
        // Leave Slint's event handling first: the drag sends it an event.
        let weak = weak.clone();
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(p) = weak.upgrade() {
                window::start_drag(p.window(), slint::LogicalPosition::new(x, y));
                crate::after_drag(save_pill_position);
            }
        });
    });
    let weak = ui.as_weak();
    pill.on_expand(move || {
        if let Some(ui) = weak.upgrade() {
            expand(&ui);
        }
    });
    sync(ui, &pill);
    PILL.with(|p| *p.borrow_mut() = Some(pill));
    Ok(())
}

/// Copies what the pill shows from the main window: limits, theme, pin.
fn sync(ui: &AppWindow, pill: &PillWindow) {
    pill.set_session(ui.get_session());
    pill.set_week(ui.get_week());
    pill.set_pinned(ui.get_pinned());
    // The pill only changes theme while hidden: no fade.
    let dark = ui.global::<Theme>().get_dark();
    pill.global::<Theme>().set_dark(dark);
    pill.global::<Clock>().set_theme(if dark { 1.0 } else { 0.0 });
}

/// Keeps the pill's limits and pin current (new data, menu changes).
pub fn update(ui: &AppWindow) {
    if let Some(p) = pill() {
        sync(ui, &p);
    }
}

/// Physical size of the pill window and the pill's top-right corner within
/// it, at `scale`.
fn geometry(pill: &PillWindow, scale: f32) -> (i32, i32, i32) {
    let width = (pill.get_window_width() * scale).round() as i32;
    let right = (pill.get_margin_right() * scale).round() as i32;
    let top = (pill.get_margin_top() * scale).round() as i32;
    (width, right, top)
}

/// The pill's top-right corner on screen, for a pill window at `p`.
fn anchor_of_pill(pill: &PillWindow, p: PhysicalPosition) -> (i32, i32) {
    let scale = window::scale_at(p.x, p.y);
    let (width, right, top) = geometry(pill, scale);
    (p.x + width - right, p.y + top)
}

/// The pill's top-right corner on screen now.
#[cfg(feature = "selftest")]
pub(crate) fn anchor() -> Option<(i32, i32)> {
    let p = pill()?;
    Some(anchor_of_pill(&p, p.window().position()))
}

/// Where to put the pill window so the pill's top-right corner is `anchor`.
fn pill_at(pill: &PillWindow, anchor: (i32, i32)) -> PhysicalPosition {
    let scale = window::scale_at(anchor.0, anchor.1);
    let (width, right, top) = geometry(pill, scale);
    PhysicalPosition::new(anchor.0 - width + right, anchor.1 - top)
}

/// Shows the pill at `anchor` (its top-right corner) and lets it grow in.
fn show_pill(pill: &PillWindow, anchor: (i32, i32)) {
    pill.window().set_position(pill_at(pill, anchor));
    let _ = pill.show();
    pill.set_open(true);
    pill.invoke_replay();
}

/// Starts collapsed (saved choice): only the pill shows. `pill_pos`: the
/// saved pill window position, if still on screen; else `fallback`, the
/// main window's top-right corner.
pub fn start_folded(ui: &AppWindow, pill_pos: Option<Position>, fallback: (i32, i32)) {
    let Some(p) = pill() else { return };
    FOLDED.with(|f| f.set(true));
    ui.set_folded(true);
    sync(ui, &p);
    let anchor = pill_pos
        .map(|pos| anchor_of_pill(&p, PhysicalPosition::new(pos.x, pos.y)))
        .filter(|a| window::on_screen(a.0 - 20, a.1 + 20))
        .unwrap_or(fallback);
    show_pill(&p, anchor);
}

/// Double-click on the main window.
pub fn collapse(ui: &AppWindow) {
    let Some(p) = pill() else { return };
    if folded() || !ui.window().is_visible() {
        return;
    }
    FOLDED.with(|f| f.set(true));
    ui.set_menu_open(false);
    crate::save_position(ui);

    let pos = ui.window().position();
    let size = ui.window().size();
    let anchor = (pos.x + size.width as i32, pos.y);
    sync(ui, &p);
    show_pill(&p, anchor);
    ui.set_folded(true);

    let weak = ui.as_weak();
    slint::Timer::single_shot(motion::length(380), move || {
        if let Some(ui) = weak.upgrade() {
            if folded() {
                let _ = ui.hide();
            }
        }
    });
    prefs::update(|s| s.collapsed = true);
    save_pill_position();
}

/// A click on the pill, or the tray's Show while collapsed.
pub fn expand(ui: &AppWindow) {
    let Some(p) = pill() else { return };
    if !folded() {
        return;
    }
    FOLDED.with(|f| f.set(false));
    save_pill_position();

    // The main window's top-right corner goes to the pill's, kept inside
    // the screen.
    let anchor = anchor_of_pill(&p, p.window().position());
    let scale = window::scale_at(anchor.0, anchor.1);
    let mut x = anchor.0 - (MAIN_WIDTH * scale).round() as i32;
    let y = anchor.1;
    if let Some((left, _, _, _)) = window::work_area_at(anchor.0 - 1, anchor.1) {
        x = x.max(left);
    }
    ui.window().set_position(PhysicalPosition::new(x, y));
    // `unfold` keeps its folded value until its change handler runs, so the
    // first frame shown is the folded panel.
    ui.set_folded(false);
    let _ = ui.show();
    ui.invoke_replay();
    p.set_open(false);

    let weak = p.as_weak();
    slint::Timer::single_shot(motion::length(340), move || {
        if let Some(p) = weak.upgrade() {
            if !folded() {
                let _ = p.hide();
            }
        }
    });
    prefs::update(|s| {
        s.collapsed = false;
        s.window = Some(Position { x, y });
    });
}

/// Saves where the pill is, while it is shown.
pub fn save_pill_position() {
    let Some(p) = pill() else { return };
    if !p.window().is_visible() {
        return;
    }
    let pos = p.window().position();
    prefs::update(|s| s.pill = Some(Position { x: pos.x, y: pos.y }));
}
