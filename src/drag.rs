//! Dragging the panel by its header and the pill, done by the
//! widget itself instead of Windows' move loop: that loop keeps a window's top
//! edge below the top of the screen, and the pill's window has room for its
//! shadow above the pill, so the pill stopped 12 px short of the top edge.
//!
//! The drag starts once the button has moved more than 4 px (the Slint side,
//! unchanged: a click or a double-click never drags; Lock position: no drag).
//! winit captures the mouse while the button is held, so every move reaches
//! the window, also outside it (`drag-move`).
//!
//! Free while it moves,
//! pulled in once let go.
//! - Each move puts the window under the cursor at the point it was grabbed,
//!   with no limit: off the screen, over the taskbar, onto another monitor.
//! - Button up (`drag-end`): what is visible (the panel, or the pill without
//!   its shadow) is pulled inside the work area of the monitor under the
//!   cursor, in 150 ms along cubic-bezier(.2, .8, .2, 1) (at once under
//!   reduce motion). Less than 8 px from an edge of it: right against that
//!   edge. Then `place::dropped` saves it.
//! - Esc: back to where the drag started.
//! - Capture lost (Alt+Tab, the Windows key): as the button coming up.
//!
//! A timer also follows the cursor and the button every 15 ms while the drag
//! runs, in case a move or the release never arrives. UI thread only.

use crate::place::{self, Area};
use crate::{motion, pill, window};
use slint::{ComponentHandle, PhysicalPosition};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

/// Closer than this to an edge of the work area once let go (logical
/// pixels): right against it.
pub const SNAP: f32 = 8.0;
/// How long the pull into the work area takes.
pub const SETTLE_MS: u64 = 150;
/// 60 frames per second, as the other animations (src/motion.rs).
const FRAME: Duration = Duration::from_micros(16_667);

/// Which window is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Panel,
    Pill,
}

struct Drag {
    which: Which,
    /// Where the cursor holds the window: from its top-left corner, in
    /// logical pixels, so it stays the same point at another monitor's scale.
    grab: (f32, f32),
    start: PhysicalPosition,
    save: fn(),
    timer: Rc<slint::Timer>,
}

/// The pull into the work area after the button came up.
struct Settle {
    which: Which,
    from: (i32, i32),
    to: (i32, i32),
    started: Instant,
    save: fn(),
    timer: Rc<slint::Timer>,
}

thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
    static SETTLE: RefCell<Option<Settle>> = const { RefCell::new(None) };
    /// A drag runs: read in the window procedure without borrowing `DRAG`.
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
}

#[cfg(feature = "selftest")]
thread_local! {
    /// Self-test: the cursor and whether the left button is held, instead of
    /// the real ones. Nothing in Windows changes.
    pub static FAKE_POINTER: Cell<Option<((i32, i32), bool)>> = const { Cell::new(None) };
}

/// The cursor on the screen, physical pixels.
fn cursor() -> (i32, i32) {
    #[cfg(feature = "selftest")]
    if let Some((at, _)) = FAKE_POINTER.with(|f| f.get()) {
        return at;
    }
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

fn button_down() -> bool {
    #[cfg(feature = "selftest")]
    if let Some((_, down)) = FAKE_POINTER.with(|f| f.get()) {
        return down;
    }
    window::left_button_down()
}

fn escape_down() -> bool {
    #[cfg(feature = "selftest")]
    if FAKE_POINTER.with(|f| f.get()).is_some() {
        return false;
    }
    unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000 != 0 }
}

/// Whether a drag runs.
pub fn active() -> bool {
    ACTIVE.with(|a| a.get())
}

/// Whether the window is still on its way into the work area.
#[cfg(feature = "selftest")]
pub fn settling() -> bool {
    SETTLE.with(|s| s.borrow().is_some())
}

/// Calls `f` with the dragged window.
fn with_window<R>(which: Which, f: impl FnOnce(&slint::Window) -> R) -> Option<R> {
    match which {
        Which::Panel => crate::ui().map(|ui| f(ui.window())),
        Which::Pill => pill::pill().map(|p| f(p.window())),
    }
}

/// What shows of the window at `pos`: the panel is its whole window, the
/// pill is inside room for its shadow. Left, top, right, bottom.
fn visible(which: Which, win: &slint::Window, pos: PhysicalPosition) -> Area {
    match which {
        Which::Panel => {
            let s = win.size();
            (pos.x, pos.y, pos.x + s.width as i32, pos.y + s.height as i32)
        }
        Which::Pill => pill::visible_at(pos).unwrap_or((pos.x, pos.y, pos.x, pos.y)),
    }
}

/// Where the window goes for the cursor at `cursor`: the point it was grabbed
/// at (`grab`, logical pixels at `scale`) under the cursor. No limit: it may
/// go off the screen.
pub fn drag_to(cursor: (i32, i32), grab: (f32, f32), scale: f32) -> (i32, i32) {
    (
        cursor.0 - (grab.0 * scale).round() as i32,
        cursor.1 - (grab.1 * scale).round() as i32,
    )
}

/// Where what is visible (`body`: left, top, right, bottom) goes once let
/// go in `area`: its top-left corner, pulled inside the area (one too big
/// keeps its top-left corner inside), then against each edge it is less
/// than `snap` pixels from. Already inside and farther from the edges: it
/// stays.
pub fn settle(body: Area, area: Area, snap: i32) -> (i32, i32) {
    let size = (body.2 - body.0, body.3 - body.1);
    let (mut x, mut y) = place::fit((body.0, body.1), size, area);
    let (left, top, right, bottom) = area;
    if x - left < snap {
        x = left;
    } else if right - (x + size.0) < snap {
        x = (right - size.0).max(left);
    }
    if y - top < snap {
        y = top;
    } else if bottom - (y + size.1) < snap {
        y = (bottom - size.1).max(top);
    }
    (x, y)
}

/// The window's place at `t` (0–1) of the pull from `from` to `to`.
pub fn settle_step(from: (i32, i32), to: (i32, i32), t: f32) -> (i32, i32) {
    let e = motion::ease(motion::curve::SNAPPY, t);
    let at = |a: i32, b: i32| a + ((b - a) as f32 * e).round() as i32;
    (at(from.0, to.0), at(from.1, to.1))
}

/// The drag starts (`start-drag`, the button held and moved past 4 px).
/// `save` keeps the place once it ends.
pub fn begin(which: Which, save: fn()) {
    if active() {
        return;
    }
    // Still on its way in from the last drag: it stops where it is.
    if let Some(s) = SETTLE.with(|s| s.borrow_mut().take()) {
        s.timer.stop();
    }
    let Some((pos, scale)) = with_window(which, |w| (w.position(), w.scale_factor())) else {
        return;
    };
    let c = cursor();
    let grab = ((c.0 - pos.x) as f32 / scale, (c.1 - pos.y) as f32 / scale);
    place::set_dragging(true);
    let timer = Rc::new(slint::Timer::default());
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(15), tick);
    DRAG.with(|d| {
        *d.borrow_mut() = Some(Drag {
            which,
            grab,
            start: pos,
            save,
            timer,
        })
    });
    ACTIVE.with(|a| a.set(true));
}

/// A move (`drag-move`): the window follows the cursor.
pub fn track() {
    let Some((which, grab)) = DRAG.with(|d| d.borrow().as_ref().map(|d| (d.which, d.grab))) else {
        return;
    };
    let c = cursor();
    with_window(which, |win| {
        let now = win.position();
        let (x, y) = drag_to(c, grab, win.scale_factor());
        if (x, y) != (now.x, now.y) {
            win.set_position(PhysicalPosition::new(x, y));
        }
    });
}

/// Every 15 ms while the drag runs.
fn tick() {
    if !active() {
        return;
    }
    if escape_down() {
        cancel();
    } else if !button_down() {
        finish();
    } else {
        track();
    }
}

fn take() -> Option<Drag> {
    ACTIVE.with(|a| a.set(false));
    let d = DRAG.with(|d| d.borrow_mut().take())?;
    d.timer.stop();
    Some(d)
}

/// The button came up (`drag-end`): the window is pulled into the work
/// area, and that place is saved.
pub fn finish() {
    if !active() {
        return;
    }
    track();
    if let Some(d) = take() {
        let_go(d.which, d.save);
    }
}

/// The drag of `which` ended where the window is now: into the work area of
/// the monitor under the cursor, moving there over `SETTLE_MS`, then saved.
fn let_go(which: Which, save: fn()) {
    let c = cursor();
    let way = with_window(which, |win| {
        let now = win.position();
        let r = visible(which, win, now);
        let area = window::work_area_at(c.0, c.1)?;
        let snap = (SNAP * win.scale_factor()).round() as i32;
        let (x, y) = settle(r, area, snap);
        Some(((now.x, now.y), (now.x + x - r.0, now.y + y - r.1)))
    })
    .flatten();
    let Some((from, to)) = way else {
        place::dropped(save);
        return;
    };
    if from == to || motion::reduce() {
        with_window(which, |w| w.set_position(PhysicalPosition::new(to.0, to.1)));
        place::dropped(save);
        return;
    }
    let timer = Rc::new(slint::Timer::default());
    timer.start(slint::TimerMode::Repeated, FRAME, settle_frame);
    SETTLE.with(|s| {
        *s.borrow_mut() = Some(Settle {
            which,
            from,
            to,
            started: Instant::now(),
            save,
            timer,
        })
    });
}

/// One frame of the pull into the work area.
fn settle_frame() {
    let Some((which, from, to, started)) =
        SETTLE.with(|s| s.borrow().as_ref().map(|s| (s.which, s.from, s.to, s.started)))
    else {
        return;
    };
    let t = started.elapsed().as_secs_f32() * 1000.0 / SETTLE_MS as f32;
    let shown = with_window(which, |w| w.is_visible()).unwrap_or(false);
    let done = t >= 1.0 || !shown;
    let (x, y) = if done { to } else { settle_step(from, to, t) };
    with_window(which, |w| {
        let p = w.position();
        if (p.x, p.y) != (x, y) {
            w.set_position(PhysicalPosition::new(x, y));
        }
    });
    if done {
        if let Some(s) = SETTLE.with(|s| s.borrow_mut().take()) {
            s.timer.stop();
            place::dropped(s.save);
        }
    }
}

/// Esc: the window goes back to where the drag started.
pub fn cancel() {
    let Some(d) = take() else { return };
    with_window(d.which, |w| w.set_position(d.start));
    place::set_dragging(false);
}

/// The window lost the mouse capture (Alt+Tab, the Windows key): the same as
/// the button coming up. Slint still sees the button held: a release
/// outside the window ends that, without a click.
pub fn capture_lost() {
    let Some(d) = take() else { return };
    let which = d.which;
    let_go(which, d.save);
    with_window(which, |w| {
        w.dispatch_event(slint::platform::WindowEvent::PointerReleased {
            position: slint::LogicalPosition::new(-10000.0, -10000.0),
            button: slint::platform::PointerEventButton::Left,
        });
    });
}

/// From the window procedure (src/window.rs): Esc pressed, or the capture
/// gone. Handled once the window procedure has returned.
pub fn on_message(escape: bool) {
    if !active() {
        return;
    }
    // The button came up: winit let go of the capture before it tells Slint,
    // whose release ends the drag.
    if !escape && !button_down() {
        return;
    }
    let _ = slint::invoke_from_event_loop(move || {
        if escape {
            cancel();
        } else {
            capture_lost();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1920 × 1040, taskbar below.
    const MAIN: Area = (0, 0, 1920, 1040);

    /// The pill at `scale`: its window's room above and left of it, and its
    /// size (pill.slint: 18 and 12 px, 162 × 42 at 100 %).
    fn pill(scale: f32) -> ((i32, i32), (i32, i32)) {
        let px = |l: f32| (l * scale).round() as i32;
        ((px(18.0), px(12.0)), (px(162.0), px(42.0)))
    }

    fn snap(scale: f32) -> i32 {
        (SNAP * scale).round() as i32
    }

    /// The window at `at` with what shows `inset` into it, `size` big; let
    /// go in `area` at `scale`: where the window ends up.
    fn dropped(at: (i32, i32), inset: (i32, i32), size: (i32, i32), area: Area, scale: f32) -> (i32, i32) {
        let body = (at.0 + inset.0, at.1 + inset.1, at.0 + inset.0 + size.0, at.1 + inset.1 + size.1);
        let (x, y) = settle(body, area, snap(scale));
        (x - inset.0, y - inset.1)
    }

    fn body(at: (i32, i32), inset: (i32, i32), size: (i32, i32)) -> Area {
        (at.0 + inset.0, at.1 + inset.1, at.0 + inset.0 + size.0, at.1 + inset.1 + size.1)
    }

    #[test]
    fn follows_the_cursor_where_it_was_grabbed() {
        assert_eq!(drag_to((500, 400), (60.0, 30.0), 1.0), (440, 370));
        assert_eq!(drag_to((537, 423), (60.0, 30.0), 1.0), (477, 393));
    }

    #[test]
    fn no_limit_while_it_moves() {
        // Past every edge, over the taskbar, onto no monitor at all: the
        // window simply follows.
        let grab = (100.0, 30.0);
        assert_eq!(drag_to((-300, 500), grab, 1.0), (-400, 470));
        assert_eq!(drag_to((900, -300), grab, 1.0), (800, -330));
        assert_eq!(drag_to((2500, 500), grab, 1.0), (2400, 470));
        assert_eq!(drag_to((900, 1060), grab, 1.0), (800, 1030));
        assert_eq!(drag_to((900, 5000), grab, 1.5), (750, 4955));
    }

    #[test]
    fn let_go_past_an_edge_comes_back_flush_at_every_scale() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let (inset, size) = pill(scale);
            let grab = (100.0, 30.0);
            let drop = |cursor| {
                let at = drag_to(cursor, grab, scale);
                body(dropped(at, inset, size, MAIN, scale), inset, size)
            };
            // Pushed far past each edge: right against it once let go, its
            // shadow room past it.
            let top = drop((900, -300));
            assert_eq!(top.1, 0, "top at {scale}");
            assert!(top.1 - inset.1 < 0, "top at {scale}");
            assert_eq!(drop((-300, 500)).0, 0, "left at {scale}");
            assert_eq!(drop((2500, 500)).2, 1920, "right at {scale}");
            assert_eq!(drop((900, 1500)).3, 1040, "bottom at {scale}");
            // Over the taskbar, partly: back above it.
            assert_eq!(drop((900, 1050)).3, 1040, "taskbar at {scale}");
            // Past a corner: into the corner.
            let corner = drop((-500, -500));
            assert_eq!((corner.0, corner.1), (0, 0), "corner at {scale}");
        }
    }

    #[test]
    fn the_panel_comes_back_flush() {
        let size = (438, 816);
        let d = |at| dropped(at, (0, 0), size, MAIN, 1.25);
        assert_eq!(d((-250, 100)), (0, 100));
        assert_eq!(d((500, -40)), (500, 0));
        assert_eq!(d((1700, 100)), (1920 - 438, 100));
        assert_eq!(d((500, 400)), (500, 1040 - 816));
        // Taller than the work area: its top (the header) stays inside.
        assert_eq!(dropped((500, 300), (0, 0), (438, 1200), MAIN, 1.0), (500, 0));
        // Wider too: its left side.
        assert_eq!(dropped((300, 300), (0, 0), (2400, 1200), MAIN, 1.0), (0, 0));
    }

    #[test]
    fn inside_and_away_from_the_edges_it_stays() {
        let (inset, size) = pill(1.25);
        for at in [(400, 300), (1000, 600)] {
            assert_eq!(dropped(at, inset, size, MAIN, 1.25), at);
        }
        let size = (438, 816);
        assert_eq!(dropped((700, 150), (0, 0), size, MAIN, 1.25), (700, 150));
    }

    #[test]
    fn closer_than_8_px_to_an_edge_snaps_flush() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let n = snap(scale);
            let (inset, size) = pill(scale);
            let put = |x: i32, y: i32| (x - inset.0, y - inset.1);
            let got = |x, y| body(dropped(put(x, y), inset, size, MAIN, scale), inset, size);
            // One pixel short of the magnet: flush.
            assert_eq!(got(n - 1, 500).0, 0, "left at {scale}");
            assert_eq!(got(800, n - 1).1, 0, "top at {scale}");
            assert_eq!(got(1920 - size.0 - (n - 1), 500).2, 1920, "right at {scale}");
            assert_eq!(got(800, 1040 - size.1 - (n - 1)).3, 1040, "bottom at {scale}");
            // Right on 8 px (or farther): it stays.
            assert_eq!(got(n, 500).0, n, "left at {scale}");
            assert_eq!(got(800, n).1, n, "top at {scale}");
            assert_eq!(got(1920 - size.0 - n, 500).2, 1920 - n, "right at {scale}");
            assert_eq!(got(800, 1040 - size.1 - n).3, 1040 - n, "bottom at {scale}");
            // Near two edges: into that corner.
            assert_eq!(got(2, 3), (0, 0, size.0, size.1), "corner at {scale}");
        }
        // 8 px at 100 %, 10 at 125 %, 12 at 150 %, 16 at 200 %.
        assert_eq!([snap(1.0), snap(1.25), snap(1.5), snap(2.0)], [8, 10, 12, 16]);
    }

    #[test]
    fn another_monitor_and_its_scale() {
        // A second monitor left of the first, at 150 %, above the first's
        // top: negative coordinates.
        let left: Area = (-2880, -300, 0, 1320);
        let (inset, size) = pill(1.5);
        let grab = (100.0, 30.0);
        let at = drag_to((-3000, -500), grab, 1.5);
        let b = body(dropped(at, inset, size, left, 1.5), inset, size);
        assert_eq!((b.0, b.1), (-2880, -300));
        let at = drag_to((100, 2000), grab, 1.5);
        let b = body(dropped(at, inset, size, left, 1.5), inset, size);
        assert_eq!((b.2, b.3), (0, 1320));
    }

    #[test]
    fn the_grabbed_point_stays_under_the_cursor_at_another_scale() {
        // Grabbed 100 × 30 logical pixels from the window's corner: 100 × 30
        // physical at 100 %, 150 × 45 at 150 % (after WM_DPICHANGED).
        assert_eq!(drag_to((1000, 500), (100.0, 30.0), 1.0), (900, 470));
        assert_eq!(drag_to((1000, 500), (100.0, 30.0), 1.5), (850, 455));
    }

    #[test]
    fn let_go_on_the_next_monitor() {
        // Side by side: 1920 at 125 %, then 1920 at 100 % to the right. The
        // work area is the one under the cursor: the pill ends wholly on it.
        let first: Area = (0, 0, 1920, 1040);
        let second: Area = (1920, 0, 3840, 1080);
        let grab = (20.0, 30.0);
        // The cursor still on the first: back left of the edge between them.
        let (inset, size) = pill(1.25);
        let at = drag_to((1919, 500), grab, 1.25);
        assert_eq!(body(dropped(at, inset, size, first, 1.25), inset, size).2, 1920);
        // On the second, just past the edge: flush against it there.
        let (inset, size) = pill(1.0);
        let at = drag_to((1925, 500), grab, 1.0);
        assert_eq!(body(dropped(at, inset, size, second, 1.0), inset, size).0, 1920);
        // Well inside the second: where it was let go.
        let at = drag_to((2100, 500), grab, 1.0);
        assert_eq!(dropped(at, inset, size, second, 1.0), (2080, 470));
    }

    #[test]
    fn the_work_area_changes() {
        // Taskbar auto-hide: the work area is the whole screen, and the pill
        // sits flush against the bottom, where the taskbar shows up.
        let (inset, size) = pill(1.25);
        let full: Area = (0, 0, 1920, 1080);
        let with_taskbar: Area = (0, 0, 1920, 1032);
        let at = dropped((800, 1080 - size.1 - inset.1 - 3), inset, size, full, 1.25);
        assert_eq!(body(at, inset, size).3, 1080);
        // The taskbar showing for a moment changes no work area: nothing
        // moves (settle in the same area).
        assert_eq!(dropped(at, inset, size, full, 1.25), at);
        // Auto-hide off: pulled in again, flush above the taskbar.
        let b = body(dropped(at, inset, size, with_taskbar, 1.25), inset, size);
        assert_eq!(b.3, 1032);
        // A panel 6 px above the new edge snaps to it as well.
        assert_eq!(dropped((500, 1032 - 816 - 6), (0, 0), (438, 816), with_taskbar, 1.25), (500, 1032 - 816));
        // A smaller resolution: back inside it.
        let small: Area = (0, 0, 1280, 680);
        assert_eq!(dropped((1500, 100), (0, 0), (438, 816), small, 1.0), (1280 - 438, 0));
        // Auto-hide on again: a bigger area moves nothing that is not near
        // its edges.
        assert_eq!(dropped((500, 1032 - 816), (0, 0), (438, 816), full, 1.25), (500, 1032 - 816));
    }

    #[test]
    fn the_pull_eases_from_where_it_was_let_go() {
        let (from, to) = ((-300, 500), (0, 500));
        assert_eq!(settle_step(from, to, 0.0), from);
        assert_eq!(settle_step(from, to, 1.0), to);
        // cubic-bezier(.2, .8, .2, 1): most of the way early on, never past.
        let mut last = from.0;
        for i in 1..=20 {
            let x = settle_step(from, to, i as f32 / 20.0).0;
            assert!(x >= last && x <= to.0, "{i}: {x}");
            last = x;
        }
        assert!(settle_step(from, to, 0.25).0 > -100);
        // Both ways at once.
        assert_eq!(settle_step((2000, -50), (1758, 0), 1.0), (1758, 0));
    }
}
