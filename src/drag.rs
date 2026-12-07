//! Dragging the panel by its header and the pill, done by the
//! widget itself instead of Windows' move loop: that loop keeps a window's top
//! edge below the top of the screen, and the pill's window has room for its
//! shadow above the pill, so the pill stopped 12 px short of the top edge.
//!
//! The drag starts once the button has moved more than 4 px (the Slint side,
//! unchanged: a click or a double-click never drags; Lock position: no drag).
//! winit captures the mouse while the button is held, so every move reaches
//! the window, also outside it (`drag-move`). Each move puts the window under
//! the cursor at the point it was grabbed, then moves it so what is visible
//! (the panel, or the pill without its shadow) is inside the work area of the
//! monitor under the cursor: right against each edge, never past it.
//!
//! - Button up (`drag-end`): the window stays, `place::dropped` saves it.
//! - Esc: back to where the drag started.
//! - Capture lost (Alt+Tab, the Windows key): stops where it is, and saves.
//!
//! A timer also follows the cursor and the button every 15 ms while the drag
//! runs, in case a move or the release never arrives. UI thread only.

use crate::place::{self, Area};
use crate::{pill, window};
use slint::{ComponentHandle, PhysicalPosition};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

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

thread_local! {
    static DRAG: RefCell<Option<Drag>> = const { RefCell::new(None) };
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
/// at (`grab`, logical pixels at `scale`) under the cursor, then moved so its
/// visible part, `inset` from the window's top-left corner and `size` big,
/// is inside `area`.
pub fn drag_to(
    cursor: (i32, i32),
    grab: (f32, f32),
    scale: f32,
    inset: (i32, i32),
    size: (i32, i32),
    area: Area,
) -> (i32, i32) {
    let x = cursor.0 - (grab.0 * scale).round() as i32;
    let y = cursor.1 - (grab.1 * scale).round() as i32;
    let (bx, by) = place::fit((x + inset.0, y + inset.1), size, area);
    (bx - inset.0, by - inset.1)
}

/// The drag starts (`start-drag`, the button held and moved past 4 px).
/// `save` keeps the place once it ends.
pub fn begin(which: Which, save: fn()) {
    if active() {
        return;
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
    let Some(area) = window::work_area_at(c.0, c.1) else { return };
    with_window(which, |win| {
        let now = win.position();
        let r = visible(which, win, now);
        let inset = (r.0 - now.x, r.1 - now.y);
        let size = (r.2 - r.0, r.3 - r.1);
        let (x, y) = drag_to(c, grab, win.scale_factor(), inset, size, area);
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

/// The button came up (`drag-end`): the window stays where it is now, which
/// is saved.
pub fn finish() {
    if !active() {
        return;
    }
    track();
    if let Some(d) = take() {
        place::dropped(d.save);
    }
}

/// Esc: the window goes back to where the drag started.
pub fn cancel() {
    let Some(d) = take() else { return };
    with_window(d.which, |w| w.set_position(d.start));
    place::set_dragging(false);
}

/// The window lost the mouse capture (Alt+Tab, the Windows key): the drag
/// stops where it is, and that place is saved. Slint still sees the button
/// held: a release outside the window ends that, without a click.
pub fn capture_lost() {
    let Some(which) = DRAG.with(|d| d.borrow().as_ref().map(|d| d.which)) else {
        return;
    };
    if let Some(d) = take() {
        place::dropped(d.save);
    }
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

    #[test]
    fn follows_the_cursor_where_it_was_grabbed() {
        let (inset, size) = pill(1.0);
        assert_eq!(drag_to((500, 400), (60.0, 30.0), 1.0, inset, size, MAIN), (440, 370));
        assert_eq!(drag_to((537, 423), (60.0, 30.0), 1.0, inset, size, MAIN), (477, 393));
    }

    #[test]
    fn the_pill_touches_every_edge_at_every_scale() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            let (inset, size) = pill(scale);
            let grab = (100.0, 30.0);
            let body = |at: (i32, i32)| (at.0 + inset.0, at.1 + inset.1, at.0 + inset.0 + size.0, at.1 + inset.1 + size.1);
            // Pushed far past each edge: right against it, its shadow room
            // past it.
            let top = drag_to((900, -300), grab, scale, inset, size, MAIN);
            assert_eq!(body(top).1, 0, "top at {scale}");
            assert!(top.1 < 0, "top at {scale}");
            let left = drag_to((-300, 500), grab, scale, inset, size, MAIN);
            assert_eq!(body(left).0, 0, "left at {scale}");
            assert!(left.0 < 0, "left at {scale}");
            let right = drag_to((2500, 500), grab, scale, inset, size, MAIN);
            assert_eq!(body(right).2, 1920, "right at {scale}");
            let bottom = drag_to((900, 1500), grab, scale, inset, size, MAIN);
            assert_eq!(body(bottom).3, 1040, "bottom at {scale}");
            // Just there, exactly: the cursor needs no push.
            let grab_px = ((grab.0 * scale).round() as i32, (grab.1 * scale).round() as i32);
            let at = (900 + grab_px.0, grab_px.1 - inset.1);
            assert_eq!(body(drag_to(at, grab, scale, inset, size, MAIN)).1, 0, "flush at {scale}");
        }
    }

    #[test]
    fn the_panel_touches_every_edge() {
        let size = (438, 816);
        let grab = (200.0, 36.0);
        assert_eq!(drag_to((-50, 400), grab, 1.25, (0, 0), size, MAIN).0, 0);
        assert_eq!(drag_to((900, -50), grab, 1.25, (0, 0), size, MAIN).1, 0);
        assert_eq!(drag_to((2500, 400), grab, 1.25, (0, 0), size, MAIN).0, 1920 - 438);
        assert_eq!(drag_to((900, 1500), grab, 1.25, (0, 0), size, MAIN).1, 1040 - 816);
    }

    #[test]
    fn another_monitor_and_its_scale() {
        // A second monitor left of the first, at 150 %, above the first's
        // top: negative coordinates.
        let left: Area = (-2880, -300, 0, 1320);
        let (inset, size) = pill(1.5);
        let grab = (100.0, 30.0);
        let at = drag_to((-3000, -500), grab, 1.5, inset, size, left);
        assert_eq!((at.0 + inset.0, at.1 + inset.1), (-2880, -300));
        let at = drag_to((100, 2000), grab, 1.5, inset, size, left);
        assert_eq!((at.0 + inset.0 + size.0, at.1 + inset.1 + size.1), (0, 1320));
    }

    #[test]
    fn the_grabbed_point_stays_under_the_cursor_at_another_scale() {
        // Grabbed 100 × 30 logical pixels from the window's corner: 100 × 30
        // physical at 100 %, 150 × 45 at 150 % (after WM_DPICHANGED).
        let (inset, size) = pill(1.0);
        assert_eq!(drag_to((1000, 500), (100.0, 30.0), 1.0, inset, size, MAIN), (900, 470));
        let (inset, size) = pill(1.5);
        assert_eq!(drag_to((1000, 500), (100.0, 30.0), 1.5, inset, size, MAIN), (850, 455));
    }

    #[test]
    fn crossing_to_the_next_monitor() {
        // Side by side: 1920 at 125 %, then 1920 at 100 % to the right. The
        // work area is the one under the cursor: the pill is wholly on one of
        // them, against the edge between them.
        let first: Area = (0, 0, 1920, 1040);
        let second: Area = (1920, 0, 3840, 1080);
        let grab = (20.0, 30.0);
        let (inset, size) = pill(1.25);
        let at = drag_to((1919, 500), grab, 1.25, inset, size, first);
        assert_eq!(at.0 + inset.0 + size.0, 1920);
        let (inset, size) = pill(1.0);
        let at = drag_to((1920, 500), grab, 1.0, inset, size, second);
        assert_eq!(at.0 + inset.0, 1920);
        let at = drag_to((2100, 500), grab, 1.0, inset, size, second);
        assert_eq!(at, (2080, 470));
    }
}
