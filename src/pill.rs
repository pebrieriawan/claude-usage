//! Collapse to the pill and back. UI thread only.
//!
//! The pill is a second window, created once at start (`create`) and then
//! only shown and hidden; neither window is ever resized or moved while an
//! animation runs. Both animations are drawn inside the windows:
//!
//! - Collapse: the pill window is placed so the pill's top-right corner is
//!   the panel's, and shown; the panel shrinks into that corner (380 ms,
//!   src/fold.rs) while the pill grows in 120 ms later (340 ms). Then the
//!   main window is hidden.
//! - Expand: the main window is placed so its top-right corner is the
//!   pill's, kept inside the screen, and shown; the panel grows out of the
//!   pill while the pill shrinks away (340 ms). Once it is open the charts
//!   replay.

use crate::{app, fold, motion, place, prefs, scale, window, AppWindow, Clock, Hover, PillWindow, Theme};
use claude_usage::settings::Position;
use slint::{ComponentHandle, PhysicalPosition};
use std::cell::{Cell, RefCell};
use std::time::Duration;

thread_local! {
    static PILL: RefCell<Option<PillWindow>> = const { RefCell::new(None) };
    static FOLDED: Cell<bool> = const { Cell::new(false) };
    /// Counts collapses and expands: work left over from an earlier one
    /// (the user was quicker) does nothing.
    static TURN: Cell<u32> = const { Cell::new(0) };
}

pub(crate) fn pill() -> Option<PillWindow> {
    PILL.with(|p| p.borrow().as_ref().map(|p| p.clone_strong()))
}

/// Whether the widget is collapsed to the pill.
pub fn folded() -> bool {
    FOLDED.with(|f| f.get())
}

fn next_turn() -> u32 {
    TURN.with(|t| {
        t.set(t.get() + 1);
        t.get()
    })
}

fn is_turn(turn: u32) -> bool {
    TURN.with(|t| t.get()) == turn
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
                place::after_drag(save_pill_position);
            }
        });
    });
    let weak = ui.as_weak();
    pill.on_expand(move || {
        if let Some(ui) = weak.upgrade() {
            expand(&ui);
        }
    });
    let weak = ui.as_weak();
    pill.on_pressed(move || {
        if let Some(ui) = weak.upgrade() {
            get_ready(&ui, 0);
        }
    });
    pill.on_released(fold::unprepare);
    sync(ui, &pill);
    PILL.with(|p| *p.borrow_mut() = Some(pill));
    no_transitions();
    Ok(())
}

/// The button is down on the pill, most likely for a click: takes the panel's
/// picture now, so it is there when the button comes up.
fn get_ready(ui: &AppWindow, tries: u32) {
    if !folded() || motion::reduce() {
        return;
    }
    // The panel opens on the pill's screen.
    let (x, y) = pill().map_or((0, 0), |p| anchor_of_pill(&p, p.window().position()));
    let scale = scale::at(x - 1, y + 1);
    scale::set(ui, scale);
    ui.invoke_finish_charts();
    fold::prepare(ui);
    // Slint knows the height of content it never drew only now. The new size
    // needs a moment.
    if !sized(ui.window().size(), place::main_size(ui, scale)) && tries < 3 {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(5), move || {
            if let Some(ui) = weak.upgrade() {
                get_ready(&ui, tries + 1);
            }
        });
    }
}

/// Whether the main window has the size it wants.
fn sized(size: slint::PhysicalSize, want: (i32, i32)) -> bool {
    size.width.abs_diff(want.0 as u32) <= 1 && size.height.abs_diff(want.1 as u32) <= 1
}

/// Turns off Windows' own show and hide animations for both windows, keeps
/// them out of Alt+Tab, and saves everything when Windows ends the
/// session, once they exist (soon after the event loop starts).
fn no_transitions() {
    slint::Timer::single_shot(Duration::from_millis(50), || {
        let (Some(ui), Some(p)) = (crate::ui(), pill()) else { return };
        // Both calls: one window may exist before the other.
        let (a, b) = (window::no_transitions(ui.window()), window::no_transitions(p.window()));
        window::tray_only(ui.window());
        window::tray_only(p.window());
        window::on_session_end(ui.window(), crate::save_all);
        window::on_session_end(p.window(), crate::save_all);
        if !(a && b) {
            no_transitions();
        }
    });
}

/// Copies what the pill shows from the main window: limits, theme, pin.
fn sync(ui: &AppWindow, pill: &PillWindow) {
    pill.set_session(ui.get_session());
    pill.set_week(ui.get_week());
    pill.set_pinned(ui.get_pinned());
    pill.set_locked(ui.get_locked());
    // The pill only changes theme while hidden: no fade.
    let dark = ui.global::<Theme>().get_dark();
    pill.global::<Theme>().set_dark(dark);
    pill.global::<Clock>().set_theme(if dark { 1.0 } else { 0.0 });
}

/// Keeps the pill's limits and pin current (new data, menu changes).
pub fn update(ui: &AppWindow) {
    if let Some(p) = pill() {
        sync(ui, &p);
        // "100%" is wider than "9%".
        if folded() {
            slint::Timer::single_shot(Duration::ZERO, place::fit_shown);
        }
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

/// Physical size of the pill itself (without its shadow) at `corner`.
pub(crate) fn pill_size(pill: &PillWindow, corner: (i32, i32)) -> (i32, i32) {
    let scale = window::scale_at(corner.0, corner.1);
    (
        (pill.get_pill_width() * scale).ceil() as i32,
        (pill.get_pill_height() * scale).ceil() as i32,
    )
}

/// Where to put the pill window so the pill's top-right corner is `anchor`,
/// or as close as the screen allows.
fn pill_at(pill: &PillWindow, anchor: (i32, i32)) -> PhysicalPosition {
    let anchor = place::fit_corner(anchor, pill_size(pill, anchor));
    let scale = window::scale_at(anchor.0, anchor.1);
    let (width, right, top) = geometry(pill, scale);
    PhysicalPosition::new(anchor.0 - width + right, anchor.1 - top)
}

/// Moves the pill back inside its monitor.
pub fn fit() {
    let Some(p) = pill() else { return };
    if !p.window().is_visible() {
        return;
    }
    let now = p.window().position();
    let want = pill_at(&p, anchor_of_pill(&p, now));
    if want != now {
        p.window().set_position(want);
    }
}

/// Shows the pill at `anchor` (its top-right corner) and lets it grow in.
fn show_pill(pill: &PillWindow, anchor: (i32, i32)) {
    pill.window().set_position(pill_at(pill, anchor));
    let _ = pill.show();
    pill.invoke_appear(true);
}

/// Starts collapsed (saved choice): only the pill shows. `pill_pos`: the
/// saved pill window position, if still on screen; else `fallback`, the
/// main window's top-right corner.
pub fn start_folded(ui: &AppWindow, pill_pos: Option<Position>, fallback: (i32, i32)) {
    let Some(p) = pill() else { return };
    FOLDED.with(|f| f.set(true));
    ui.global::<Clock>().set_unfold(0.0);
    ui.global::<Clock>().set_unfade(0.0);
    ui.set_folding(true);
    sync(ui, &p);
    let anchor = pill_pos
        .map(|pos| anchor_of_pill(&p, PhysicalPosition::new(pos.x, pos.y)))
        .filter(|a| window::on_screen(a.0 - 20, a.1 + 20))
        .unwrap_or(fallback);
    show_pill(&p, anchor);
    p.invoke_replay();
}

/// Double-click on the main window, or the menu's "Collapse to pill".
pub fn collapse(ui: &AppWindow) {
    let Some(p) = pill() else { return };
    if folded() || !ui.window().is_visible() {
        return;
    }
    let start = motion::now_ms();
    motion::mark("start");
    let turn = next_turn();
    FOLDED.with(|f| f.set(true));
    // Gone at once: it is not part of the panel's picture.
    ui.set_menu_open(false);
    for channel in [motion::MENU_FADE, motion::PANEL_GROW] {
        ui.global::<Clock>().invoke_run(channel, -1.0, 0.0, 0, 0, 0);
    }
    // No chart details in the panel's picture.
    ui.global::<Hover>().set_off(true);

    let pos = ui.window().position();
    let size = ui.window().size();
    if !motion::reduce() {
        fold::start(ui, (size.width as f32, 0.0));
    }
    motion::mark("picture");
    sync(ui, &p);
    p.window().set_position(pill_at(&p, (pos.x + size.width as i32, pos.y)));
    motion::mark("place");
    motion::since(start, || {
        ui.invoke_fold(true);
        p.invoke_appear(true);
        // Showing a window takes some milliseconds: after the panel's first
        // frames, and before the pill starts to grow in (120 ms).
        let weak = p.as_weak();
        motion::after(50, move || {
            if let (Some(p), true) = (weak.upgrade(), is_turn(turn)) {
                let _ = p.show();
                let at = p.window().position();
                prefs::update_soon(|s| s.pill = Some(Position { x: at.x, y: at.y }));
            }
        });
        let weak = ui.as_weak();
        motion::after(380, move || {
            if let Some(ui) = weak.upgrade() {
                hide_main(&ui, turn);
            }
        });
    });
    prefs::update_soon(|s| {
        s.collapsed = true;
        s.window = Some(Position { x: pos.x, y: pos.y });
    });
    motion::mark("rest");
}

/// Hides the main window after a collapse. Not while the double-click's
/// button is still held: its release belongs to this window.
fn hide_main(ui: &AppWindow, turn: u32) {
    if !is_turn(turn) {
        return;
    }
    if window::left_button_down() {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(20), move || {
            if let Some(ui) = weak.upgrade() {
                hide_main(&ui, turn);
            }
        });
        return;
    }
    let _ = ui.hide();
    // Nothing to see when the window is next shown.
    ui.set_folding(true);
    fold::clear();
    // The tip how to collapse is over.
    app::with_app(app::App::wake);
}

/// Whether the panel or the pill shows.
pub fn widget_shown(ui: &AppWindow) -> bool {
    ui.window().is_visible() || pill().is_some_and(|p| p.window().is_visible())
}

/// Hides the widget to the tray, panel or pill (the tray's click, Close to
/// tray), and saves where it was. A collapse or expand still running stops
/// where it is: its timers do nothing any more. The next `show_again` brings
/// back what was hidden.
pub fn hide(ui: &AppWindow) {
    next_turn();
    save_pill_position();
    crate::save_position(ui);
    if let Some(p) = pill() {
        let _ = p.hide();
    }
    let _ = ui.hide();
    // As a finished collapse or expand leaves it.
    ui.set_folding(folded());
    fold::clear();
    prefs::flush();
}

/// Shows the pill again when the widget is collapsed: where it was, or
/// brought to the front if it shows. False: not collapsed (the panel is the
/// caller's).
pub fn show_again() -> bool {
    let Some(p) = pill() else { return false };
    if !folded() {
        return false;
    }
    if !p.window().is_visible() {
        let corner = anchor_of_pill(&p, p.window().position());
        show_pill(&p, corner);
        p.invoke_replay();
    }
    window::bring_to_front(p.window());
    true
}

/// A click on the pill.
pub fn expand(ui: &AppWindow) {
    let Some(p) = pill() else { return };
    if !folded() {
        return;
    }
    let start = motion::now_ms();
    motion::mark("start");
    let turn = next_turn();
    FOLDED.with(|f| f.set(false));
    ui.global::<Hover>().set_off(true);

    let pill_pos = p.window().position();
    let corner = anchor_of_pill(&p, pill_pos);
    let at = place::main_at_pill(ui, corner);
    ui.window().set_position(at);
    scale::set(ui, scale::at(corner.0 - 1, corner.1 + 1));
    // Still transparent: the panel's picture comes first.
    let _ = ui.show();
    motion::mark("show");
    grow(ui, turn, corner, start, 0);
    prefs::update_soon(|s| {
        s.collapsed = false;
        s.pill = Some(Position { x: pill_pos.x, y: pill_pos.y });
        s.window = Some(Position { x: at.x, y: at.y });
    });
    motion::mark("rest");
}

/// Starts the expand animation once the window has its size: a window shown
/// for the first time, or on another monitor, gets it a moment later.
/// `start`: when the click came.
fn grow(ui: &AppWindow, turn: u32, corner: (i32, i32), start: i64, tries: u32) {
    let Some(p) = pill() else { return };
    let win = ui.window();
    let (size, want) = (win.size(), place::main_size(ui, win.scale_factor()));
    if !sized(size, want) && tries < 40 {
        scale::set(ui, win.scale_factor());
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(5), move || {
            if let (Some(ui), true) = (weak.upgrade(), is_turn(turn)) {
                grow(&ui, turn, corner, motion::now_ms(), tries + 1);
            }
        });
        return;
    }
    // The panel grows out of the pill's corner: its own top-right corner,
    // unless it had to move to stay on the screen.
    let at = win.position();
    let origin = (
        (corner.0 - at.x).clamp(0, size.width as i32) as f32,
        (corner.1 - at.y).clamp(0, size.height as i32) as f32,
    );
    ui.invoke_finish_charts();
    if motion::reduce() || !fold::start(ui, origin) {
        ui.set_folding(false);
    }
    motion::mark("picture");
    motion::since(start, || {
        ui.invoke_fold(false);
        p.invoke_appear(false);
        let weak = p.as_weak();
        motion::after(340, move || {
            if let (Some(p), true) = (weak.upgrade(), is_turn(turn)) {
                let _ = p.hide();
            }
        });
        let weak = ui.as_weak();
        motion::after(380, move || {
            if let (Some(ui), true) = (weak.upgrade(), is_turn(turn)) {
                ui.set_folding(false);
                fold::clear();
                place::fit_main(&ui);
                ui.invoke_replay();
            }
        });
    });
    // The pill goes away above the panel.
    window::raise(p.window());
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
