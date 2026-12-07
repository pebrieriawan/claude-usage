//! Collapse to the pill and back. UI thread only.
//!
//! The pill is a second window, created once at start (`create`) and then
//! only shown and hidden; neither window is ever resized or moved while an
//! animation runs. Both animations are drawn inside the windows:
//!
//! Both turn about a corner: the corner of
//! the work area nearest to the middle of the panel (collapse) or of the
//! pill (expand), on the monitor it is on (`place::nearest`).
//!
//! - Collapse: the pill window is placed so the pill's corner is that corner
//!   of the panel, and shown; the panel shrinks into that corner (380 ms,
//!   src/fold.rs) while the pill grows in 120 ms later (340 ms). Then the
//!   main window is hidden. A panel still where the pill opened it (it was
//!   moved to fit on the screen) sends the pill back to its own place.
//! - Expand: the main window is placed so that corner of it is the pill's,
//!   moved as far as needed to be on the screen, and shown; the panel grows
//!   out of the pill while the pill shrinks away (340 ms). Once it is open
//!   the charts replay.
//!
//! Places are those of the pill and the panel themselves, not of their
//! windows: the pill's shadow may go past the screen's edge.

use crate::place::{Area, Corner};
use crate::{app, fold, motion, place, prefs, scale, window, AppWindow, Clock, Hover, PillWindow, Theme};
use claude_usage::settings::{Position, Settings};
use slint::{ComponentHandle, PhysicalPosition};
use std::cell::{Cell, RefCell};
use std::time::Duration;

thread_local! {
    static PILL: RefCell<Option<PillWindow>> = const { RefCell::new(None) };
    static FOLDED: Cell<bool> = const { Cell::new(false) };
    /// Counts collapses and expands: work left over from an earlier one
    /// (the user was quicker) does nothing.
    static TURN: Cell<u32> = const { Cell::new(0) };
    /// The pill's corner: the side of its window it sits at (`left`) and
    /// where it grows from. Changed only while the pill is hidden.
    static CORNER: Cell<Corner> = const { Cell::new(Corner::TOP_RIGHT) };
    /// Where the last expand put the panel.
    static OPENED_AT: Cell<Option<(i32, i32)>> = const { Cell::new(None) };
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
    let (x, y) = pill().map_or((0, 0), |p| {
        let (at, c) = opening(&p);
        place::inside(at, c)
    });
    let scale = scale::at(x, y);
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

/// The pill window at `scale`, physical pixels: its width, and the room for
/// the shadow left, right and above the pill.
struct Room {
    width: i32,
    left: i32,
    right: i32,
    top: i32,
}

fn room(pill: &PillWindow, scale: f32) -> Room {
    let px = |l: f32| (l * scale).round() as i32;
    Room {
        width: px(pill.get_window_width()),
        left: px(pill.get_margin_left()),
        right: px(pill.get_margin_right()),
        top: px(pill.get_margin_top()),
    }
}

/// Physical size of the pill itself (without its shadow) at `scale`.
fn size_at(pill: &PillWindow, scale: f32) -> (i32, i32) {
    (
        (pill.get_pill_width() * scale).ceil() as i32,
        (pill.get_pill_height() * scale).ceil() as i32,
    )
}

/// The pill itself, at full size, for a pill window at `pos` with the pill
/// at its left side or not: left, top, right, bottom.
fn body_at(pill: &PillWindow, pos: PhysicalPosition, left: bool) -> Area {
    let scale = window::scale_at(pos.x, pos.y);
    let r = room(pill, scale);
    let (w, h) = size_at(pill, scale);
    let x = if left { pos.x + r.left } else { pos.x + r.width - r.right - w };
    let y = pos.y + r.top;
    (x, y, x + w, y + h)
}

/// The pill itself for its window at `pos`.
fn body(pill: &PillWindow, pos: PhysicalPosition) -> Area {
    body_at(pill, pos, CORNER.with(|c| c.get()).left)
}

/// Where the pill window goes so the pill's top-left corner is `at`.
fn window_for(pill: &PillWindow, at: (i32, i32)) -> PhysicalPosition {
    let scale = window::scale_at(at.0, at.1);
    let r = room(pill, scale);
    let (w, _) = size_at(pill, scale);
    let x = if CORNER.with(|c| c.get()).left { at.0 - r.left } else { at.0 - r.width + r.right + w };
    PhysicalPosition::new(x, at.1 - r.top)
}

/// Gives the pill its corner: the side of its window, and where it grows
/// from. Only while it is hidden: the pill would jump sideways.
fn set_corner(pill: &PillWindow, c: Corner) {
    CORNER.with(|k| k.set(c));
    pill.set_align_left(c.left);
    set_origin(pill, c);
}

/// Where the pill grows from and shrinks into.
fn set_origin(pill: &PillWindow, c: Corner) {
    pill.set_from_left(c.left);
    pill.set_from_bottom(c.bottom);
}

/// Where the pill window goes so the pill's corner `c` is at `at`, or as
/// close as the screen allows.
fn pill_at(pill: &PillWindow, at: (i32, i32), c: Corner) -> PhysicalPosition {
    let (x, y) = place::inside(at, c);
    let size = size_at(pill, window::scale_at(x, y));
    let top_left = place::fit_on_screen(place::top_left(at, size, c), size);
    window_for(pill, top_left)
}

/// The corner the panel opens from: the screen's corner nearest to the
/// pill, and that corner of the pill.
fn opening(pill: &PillWindow) -> ((i32, i32), Corner) {
    let r = body(pill, pill.window().position());
    let c = place::nearest_on_screen(r);
    (place::point(r, c), c)
}

/// The pill's place in `s`: its own corner, the one the panel opens from.
fn saved_corner(pill: &PillWindow, s: &Settings) -> Option<((i32, i32), Corner)> {
    let p = s.pill?;
    let r = body_at(pill, PhysicalPosition::new(p.x, p.y), s.pill_left);
    let c = place::nearest_on_screen(r);
    Some((place::point(r, c), c))
}

/// Keeps where the pill window is, and at which side of it the pill sits.
fn keep_place(s: &mut Settings, at: PhysicalPosition) {
    s.pill = Some(Position { x: at.x, y: at.y });
    s.pill_left = CORNER.with(|c| c.get()).left;
}

/// Self-test: the pill itself (left, top, right, bottom), its corner and
/// that corner's place on screen.
#[cfg(feature = "selftest")]
pub(crate) fn rect() -> Option<Area> {
    let p = pill()?;
    Some(body(&p, p.window().position()))
}

#[cfg(feature = "selftest")]
pub(crate) fn corner() -> Corner {
    CORNER.with(|c| c.get())
}

#[cfg(feature = "selftest")]
pub(crate) fn anchor() -> Option<(i32, i32)> {
    Some(place::point(rect()?, corner()))
}

/// Self-test: the corner a click on the pill opens the panel from.
#[cfg(feature = "selftest")]
pub(crate) fn opens_from() -> Option<((i32, i32), Corner)> {
    Some(opening(&pill()?))
}

/// Self-test: puts the pill's top-left corner at `at`, as a drag could.
#[cfg(feature = "selftest")]
pub(crate) fn put(at: (i32, i32)) {
    if let Some(p) = pill() {
        p.window().set_position(window_for(&p, at));
    }
}

/// Moves the pill back inside its monitor.
pub fn fit() {
    let Some(p) = pill() else { return };
    if !p.window().is_visible() {
        return;
    }
    let r = body(&p, p.window().position());
    let size = (r.2 - r.0, r.3 - r.1);
    let to = place::fit_on_screen((r.0, r.1), size);
    if to != (r.0, r.1) {
        p.window().set_position(window_for(&p, to));
    }
}

/// Shows the pill at the corner of `rect` (the panel, or the pill's own
/// place) nearest to the screen's, and lets it grow in from there.
fn show_pill(pill: &PillWindow, rect: Area) {
    let c = place::nearest_on_screen(rect);
    set_corner(pill, c);
    pill.window().set_position(pill_at(pill, place::point(rect, c), c));
    let _ = pill.show();
    pill.invoke_appear(true);
}

/// Starts collapsed (saved choice): only the pill shows. `s.pill`: the saved
/// pill window position, if the pill is still on a screen; else at the
/// corner of `fallback`, the main window.
pub fn start_folded(ui: &AppWindow, s: &Settings, fallback: Area) {
    let Some(p) = pill() else { return };
    FOLDED.with(|f| f.set(true));
    ui.global::<Clock>().set_unfold(0.0);
    ui.global::<Clock>().set_unfade(0.0);
    ui.set_folding(true);
    sync(ui, &p);
    let rect = s
        .pill
        .map(|pos| body_at(&p, PhysicalPosition::new(pos.x, pos.y), s.pill_left))
        .filter(|r| window::on_screen((r.0 + r.2) / 2, (r.1 + r.3) / 2))
        .unwrap_or(fallback);
    show_pill(&p, rect);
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
    // The panel itself: the window can still have the room for the menu.
    let height = ((ui.get_panel_height() * ui.window().scale_factor()).round() as i32).clamp(1, size.height as i32);
    let panel = (pos.x, pos.y, pos.x + size.width as i32, pos.y + height);
    let (at, c) = back_home(ui, &p, (pos.x, pos.y)).unwrap_or_else(|| {
        let c = place::nearest_on_screen(panel);
        (place::point(panel, c), c)
    });
    if !motion::reduce() {
        let origin = ((at.0 - pos.x).clamp(0, size.width as i32), (at.1 - pos.y).clamp(0, height));
        fold::start(ui, (origin.0 as f32, origin.1 as f32));
    }
    motion::mark("picture");
    sync(ui, &p);
    set_corner(&p, c);
    p.window().set_position(pill_at(&p, at, c));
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
                prefs::update_soon(|s| keep_place(s, at));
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

/// The pill's own place and corner, if the panel at `panel` is where the
/// pill opened it: the panel may have moved to fit on the screen, and the
/// pill goes back where it was. Also after a restart.
fn back_home(ui: &AppWindow, pill: &PillWindow, panel: (i32, i32)) -> Option<((i32, i32), Corner)> {
    let (at, c) = saved_corner(pill, &prefs::get())?;
    let opened = OPENED_AT.with(|o| o.get()) == Some(panel);
    let p = place::main_at_pill(ui, at, c);
    (opened || (p.x, p.y) == panel).then_some((at, c))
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
        show_pill(&p, body(&p, p.window().position()));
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
    let (corner, c) = opening(&p);
    // It shrinks into the corner the panel grows out of.
    set_origin(&p, c);
    let at = place::main_at_pill(ui, corner, c);
    ui.window().set_position(at);
    OPENED_AT.with(|o| o.set(Some((at.x, at.y))));
    let (x, y) = place::inside(corner, c);
    scale::set(ui, scale::at(x, y));
    // Still transparent: the panel's picture comes first.
    let _ = ui.show();
    motion::mark("show");
    grow(ui, turn, corner, start, 0);
    prefs::update_soon(|s| {
        s.collapsed = false;
        keep_place(s, pill_pos);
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
    // The panel grows out of the pill's corner: the same corner of its own,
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
                let at = ui.window().position();
                OPENED_AT.with(|o| o.set(Some((at.x, at.y))));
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
    prefs::update(|s| keep_place(s, pos));
}
