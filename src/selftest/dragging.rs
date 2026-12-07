//! `--selftest drag` (steps 95-97): the widget's own drag
//! (src/drag.rs) of the panel by its header and of the pill.
//!
//! The drag runs as a real one does: Slint's pointer events go to the
//! widget's own windows (`dispatch_event`), and they start, move and end the
//! drag through the same callbacks. Only the cursor's place on the screen and
//! the left button's state come from a stand-in (`drag::FAKE_POINTER`), not
//! from Windows; Esc and a lost capture are window messages sent to the
//! widget's own window. No OS input.
//!
//! The real cursor stays where it is. A window moved away from under it gets
//! a "cursor left" from Windows, which Slint passes on as a `cancel` of the
//! press here (Slint's winit backend does not while the real button is
//! held): the drag goes on, as it does then, and ends once the stand-in
//! button is up.
//!
//! - 95: the panel pushed past each edge of `look`'s made-up screen
//!   (1920 × 1040, at the real monitor's scale): right against it while the
//!   button is held and after it is up, saved; 7 px short of the top stays
//!   7 px short (no snapping).
//! - 96: the same for the pill: the pill itself against the edge, its
//!   shadow's room past it; still collapsed.
//! - 97: Esc (back to the start, nothing saved, no click), a lost capture
//!   (stops there and saved), Lock position, the 4 px threshold, a click on
//!   the pill opens the panel, a double-click on the header collapses it.

use super::*;
use crate::drag::{self, FAKE_POINTER};
use crate::place::Area;
use crate::window::FAKE_SCREEN;
use crate::MenuAction;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{WM_CAPTURECHANGED, WM_KEYDOWN};

const AREA: Area = (0, 0, 1920, 1040);
/// In the header, on no button (as look.rs step 65).
const HEADER: (f32, f32) = (200.0, 36.0);

#[derive(Clone, Copy, Debug)]
enum Edge {
    Left,
    Top,
    Right,
    Bottom,
}

const EDGES: [Edge; 4] = [Edge::Left, Edge::Top, Edge::Right, Edge::Bottom];

#[derive(Clone, Copy, PartialEq)]
enum Which {
    Panel,
    Pill,
}

fn with_win<R>(which: Which, f: impl FnOnce(&slint::Window) -> R) -> R {
    match which {
        Which::Panel => f(ui().window()),
        Which::Pill => f(pill_window().window()),
    }
}

/// Where the drag grabs it, in the window.
fn grab_point(which: Which) -> (f32, f32) {
    match which {
        Which::Panel => HEADER,
        Which::Pill => PILL,
    }
}

/// The whole window on the screen.
fn window_rect(which: Which) -> Area {
    let (p, s) = with_win(which, |w| (w.position(), w.size()));
    (p.x, p.y, p.x + s.width as i32, p.y + s.height as i32)
}

/// What shows: the panel, or the pill without its shadow.
fn visible(which: Which) -> Area {
    match which {
        Which::Panel => window_rect(which),
        Which::Pill => pill::rect().unwrap_or_default(),
    }
}

fn against(edge: Edge, r: Area) -> bool {
    match edge {
        Edge::Left => r.0 == AREA.0,
        Edge::Top => r.1 == AREA.1,
        Edge::Right => r.2 == AREA.2,
        Edge::Bottom => r.3 == AREA.3,
    }
}

fn on_screen(r: Area) -> bool {
    r.0 >= AREA.0 && r.1 >= AREA.1 && r.2 <= AREA.2 && r.3 <= AREA.3
}

/// The window's shadow room goes past the edge (the pill's), or the
/// window ends there (the panel's).
fn past(edge: Edge, w: Area) -> bool {
    match edge {
        Edge::Left => w.0 < AREA.0,
        Edge::Top => w.1 < AREA.1,
        Edge::Right => w.2 > AREA.2,
        Edge::Bottom => w.3 > AREA.3,
    }
}

/// The stand-in cursor now.
fn cursor() -> (i32, i32) {
    FAKE_POINTER.with(|f| f.get()).map(|(at, _)| at).unwrap_or_default()
}

/// The cursor 400 px past `edge`, from where it is.
fn beyond(edge: Edge) -> (i32, i32) {
    let c = cursor();
    match edge {
        Edge::Left => (AREA.0 - 400, c.1),
        Edge::Top => (c.0, AREA.1 - 400),
        Edge::Right => (AREA.2 + 400, c.1),
        Edge::Bottom => (c.0, AREA.3 + 400),
    }
}

/// The button goes down on `at` of the window and moves `by` logical px
/// to the right, the stand-in cursor with it.
fn press_and_move(which: Which, by: f32) {
    let at = grab_point(which);
    let moved = (at.0 + by, at.1);
    with_win(which, |w| {
        pointer_on(w, at, true);
        press(w, at);
        pointer_on(w, moved, true);
        hover(w, moved);
    });
}

/// The cursor to `to` (screen, physical pixels), the button held: the move
/// as winit gives it to Slint, in the window's coordinates.
fn move_to(which: Which, to: (i32, i32)) {
    FAKE_POINTER.with(|f| f.set(Some((to, true))));
    with_win(which, |w| {
        let (p, s) = (w.position(), w.scale_factor());
        hover(w, ((to.0 - p.x) as f32 / s, (to.1 - p.y) as f32 / s));
    });
}

/// The button comes up where the cursor is. The stand-in stays (button up),
/// so a drag Slint no longer follows ends on its own timer, there.
fn let_go(which: Which) {
    let to = cursor();
    FAKE_POINTER.with(|f| f.set(Some((to, false))));
    with_win(which, |w| {
        let (p, s) = (w.position(), w.scale_factor());
        release(w, ((to.0 - p.x) as f32 / s, (to.1 - p.y) as f32 / s));
    });
}

/// The button comes up on `at` of the window (logical pixels).
fn let_go_at(which: Which, at: (f32, f32)) {
    with_win(which, |w| {
        pointer_on(w, at, false);
        release(w, at);
    });
}

/// Where it is saved.
fn saved_at(which: Which) -> Option<(i32, i32)> {
    let s = saved();
    let p = match which {
        Which::Panel => s.window,
        Which::Pill => s.pill,
    };
    p.map(|p| (p.x, p.y))
}

fn at(which: Which) -> (i32, i32) {
    let p = with_win(which, |w| w.position());
    (p.x, p.y)
}

/// Puts the window in the middle of the screen, as a drag that ended there.
fn middle(which: Which) {
    match which {
        Which::Panel => {
            put(700, 150);
            place::fit_main(&ui());
        }
        Which::Pill => {
            pill::put((880, 500));
            place::dropped(pill::save_pill_position);
        }
    }
}

pub fn run() {
    let mut s = Script::new().then(1500, || {
        begin(95, "Panel dragged past every edge");
        // The pill is drawn at the real monitor's scale (src/selftest/anchor.rs).
        let scale = crate::window::scale_at(100, 100);
        note(format!("screen {AREA:?} at {}%", scale * 100.0));
        FAKE_SCREEN.with(|f| f.set(Some((AREA, scale))));
        middle(Which::Panel);
    });
    for edge in EDGES {
        s = edge_case(s, Which::Panel, edge);
    }
    s = short_of_top(s, Which::Panel);
    s = s
        .then(300, || {
            middle(Which::Panel);
            pill::collapse(&ui());
        })
        .then(900, || {
            begin(96, "Pill dragged past every edge");
            check(pill::folded(), "not collapsed");
            middle(Which::Pill);
        });
    for edge in EDGES {
        s = edge_case(s, Which::Pill, edge);
    }
    s = short_of_top(s, Which::Pill);
    s = s.then(300, || {
        begin(97, "Esc, lost capture, lock, threshold, click, double-click");
        middle(Which::Pill);
    });
    s = escape(s, Which::Pill);
    s = capture_lost(s, Which::Pill);
    s = locked(s, Which::Pill);
    s = s
        // A move of 3 px is no drag: the click opens the panel.
        .then(300, || {
            let before = at(Which::Pill);
            press_and_move(Which::Pill, 3.0);
            check(!drag::active(), "pill: a 3 px move started a drag");
            let_go_at(Which::Pill, (PILL.0 + 3.0, PILL.1));
            check(at(Which::Pill) == before, "pill: moved by a click");
        })
        .then(1600, || {
            check(!pill::folded() && ui().window().is_visible(), "pill: the click did not open the panel");
            middle(Which::Panel);
        });
    s = escape(s, Which::Panel);
    s = capture_lost(s, Which::Panel);
    s = locked(s, Which::Panel);
    let before = Rc::new(Cell::new((0, 0)));
    let (b1, b2) = (before.clone(), before);
    s.then(700, move || {
        b1.set(at(Which::Panel));
        press_and_move(Which::Panel, 3.0);
        check(!drag::active(), "panel: a 3 px move started a drag");
        let_go_at(Which::Panel, (HEADER.0 + 3.0, HEADER.1));
        check(at(Which::Panel) == b1.get(), "panel: moved by a click");
    })
    // Past the double-click time: the next press is a first one again.
    .then(700, || double_click(ui().window(), HEADER))
    .then(900, move || {
        check(pill::folded() && !ui().window().is_visible(), "the double-click did not collapse the panel");
        check(!drag::active(), "the double-click started a drag");
        note(format!("panel was at {:?}", b2.get()));
        pill::expand(&ui());
    })
    .then(1500, || {
        check(!pill::folded(), "not expanded");
        pointer_off();
        FAKE_SCREEN.with(|f| f.set(None));
    })
    .then(300, finish)
    .play();
}

fn name(which: Which) -> &'static str {
    match which {
        Which::Panel => "panel",
        Which::Pill => "pill",
    }
}

/// Pushed past `edge`: right against it while the button is held and once
/// it is up, saved there.
fn edge_case(s: Script, which: Which, edge: Edge) -> Script {
    let what = format!("{}, {edge:?}", name(which));
    let held = Rc::new(Cell::new((0, 0)));
    let (h1, h2) = (held.clone(), held);
    let (w1, w2, w3) = (what.clone(), what.clone(), what);
    s.then(300, move || {
        middle(which);
    })
    .then(300, move || {
        let what = w1;
        press_and_move(which, 12.0);
        check(drag::active(), format!("{what}: drag not started"));
        move_to(which, beyond(edge));
        let (r, w) = (visible(which), window_rect(which));
        note(format!("{what}, held: {r:?}, its window {w:?}"));
        check(against(edge, r), format!("{what}: not against the edge while held"));
        check(on_screen(r), format!("{what}: past the edge while held"));
        if which == Which::Pill {
            check(past(edge, w), format!("{what}: the shadow's room does not go past the edge"));
        }
        h1.set(at(which));
    })
    // The button still held: the drag's own timer keeps it there.
    .then(100, move || {
        let what = w2;
        check(drag::active(), format!("{what}: drag ended while held"));
        check(at(which) == h2.get(), format!("{what}: moved while held still"));
        let_go(which);
    })
    .then(400, move || {
        let what = w3;
        check(!drag::active(), format!("{what}: drag not ended"));
        let r = visible(which);
        note(format!("{what}, dropped: {r:?}"));
        check(against(edge, r) && on_screen(r), format!("{what}: not against the edge once dropped"));
        check(saved_at(which) == Some(at(which)), format!("{what}: not saved ({:?})", saved_at(which)));
        match which {
            Which::Panel => check(!pill::folded() && ui().window().is_visible(), format!("{what}: not the panel")),
            Which::Pill => check(pill::folded() && !ui().window().is_visible(), format!("{what}: the pill opened")),
        }
    })
}

/// Dragged up to 7 px below the top: it stays there, no snapping.
fn short_of_top(s: Script, which: Which) -> Script {
    s.then(300, move || middle(which)).then(300, move || {
        let what = format!("{}, 7 px below the top", name(which));
        press_and_move(which, 12.0);
        let up = 7 - visible(which).1;
        let c = cursor();
        move_to(which, (c.0, c.1 + up));
        let_go(which);
        let r = visible(which);
        note(format!("{what}: {r:?}"));
        check(r.1 == AREA.1 + 7, format!("{what}: at {}", r.1));
    })
}

/// Esc during the drag: back where it started, nothing saved; the release
/// that follows is no click.
fn escape(s: Script, which: Which) -> Script {
    let start = Rc::new(Cell::new(((0, 0), None)));
    let (s1, s2) = (start.clone(), start);
    s.then(300, move || {
        let what = name(which);
        s1.set((at(which), saved_at(which)));
        press_and_move(which, 12.0);
        let c = cursor();
        move_to(which, (c.0 - 200, c.1 + 150));
        check(at(which) != s1.get().0, format!("{what}, Esc: not dragged"));
        with_win(which, |w| crate::window::send(w, WM_KEYDOWN, VK_ESCAPE.0 as usize, 0));
    })
    .then(200, move || {
        let what = name(which);
        let (start, kept) = s2.get();
        check(!drag::active(), format!("{what}, Esc: drag not ended"));
        check(at(which) == start, format!("{what}, Esc: at {:?}, not back at {start:?}", at(which)));
        // Released on the grabbed point itself.
        let g = grab_point(which);
        let_go_at(which, (g.0 + 12.0, g.1));
        check(at(which) == start, format!("{what}, Esc: moved by the release"));
        check(saved_at(which) == kept, format!("{what}, Esc: saved"));
        note(format!("{what}, Esc: back at {start:?}"));
    })
    .then(900, move || {
        let what = name(which);
        match which {
            Which::Panel => check(!pill::folded(), format!("{what}, Esc: collapsed")),
            Which::Pill => check(pill::folded(), format!("{what}, Esc: the release opened the panel")),
        }
    })
}

/// The capture lost (Alt+Tab, the Windows key) with the button still held:
/// the drag stops where it is, which is saved; later moves and the release
/// do nothing.
fn capture_lost(s: Script, which: Which) -> Script {
    let there = Rc::new(Cell::new((0, 0)));
    let (t1, t2) = (there.clone(), there);
    s.then(300, move || {
        middle(which);
        press_and_move(which, 12.0);
        let c = cursor();
        move_to(which, (c.0 - 150, c.1 + 120));
        t1.set(at(which));
        // To no window: lparam 0.
        with_win(which, |w| crate::window::send(w, WM_CAPTURECHANGED, 0, 0));
    })
    .then(200, move || {
        let what = name(which);
        let there = t2.get();
        check(!drag::active(), format!("{what}, capture lost: drag not ended"));
        check(at(which) == there, format!("{what}, capture lost: not where it was"));
        let c = cursor();
        move_to(which, (c.0 - 100, c.1));
        check(at(which) == there, format!("{what}, capture lost: still follows the cursor"));
        let g = grab_point(which);
        let_go_at(which, (g.0 + 12.0, g.1));
        check(at(which) == there, format!("{what}, capture lost: moved by the release"));
    })
    .then(500, move || {
        let what = name(which);
        check(saved_at(which) == Some(at(which)), format!("{what}, capture lost: not saved"));
        match which {
            Which::Panel => check(!pill::folded(), format!("{what}, capture lost: collapsed")),
            Which::Pill => check(pill::folded(), format!("{what}, capture lost: the release opened the panel")),
        }
        note(format!("{what}, capture lost: stopped at {:?}", at(which)));
    })
}

/// Lock position: a press that moves 30 px is no drag.
fn locked(s: Script, which: Which) -> Script {
    s.then(300, move || {
        let what = name(which);
        crate::menu_action(&ui(), MenuAction::ToggleLock);
        check(ui().get_locked() && pill_window().get_locked(), format!("{what}: not locked"));
        let before = at(which);
        press_and_move(which, 30.0);
        check(!drag::active(), format!("{what}: dragged while locked"));
        check(at(which) == before, format!("{what}: moved while locked"));
        // Up outside the window: no click.
        let g = grab_point(which);
        let_go_at(which, (g.0, -40.0));
        crate::menu_action(&ui(), MenuAction::ToggleLock);
        check(!ui().get_locked(), format!("{what}: still locked"));
    })
}
