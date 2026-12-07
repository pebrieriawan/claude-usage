//! `--selftest drag` (steps 95-98): the widget's own drag
//! (src/drag.rs) of the panel by its header and of the pill: free while it
//! moves, pulled into the work area once let go.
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
//!   (1920 × 1040, at the real monitor's scale): past it while the button is
//!   held; once it is up, on its way back (not a jump) and after 150 ms
//!   right against the edge, saved. Let go one pixel short of the 8 px
//!   magnet: flush; right on it: it stays.
//! - 96: the same for the pill: the pill itself against the edge, its
//!   shadow's room past it; still collapsed.
//! - 97: Esc (back to the start, nothing saved, no click), a lost capture
//!   past an edge (pulled in as a release, and saved), Lock position, the
//!   4 px threshold, a click on the pill opens the panel, a double-click on
//!   the header collapses it.
//! - 98: the work area changes (taskbar auto-hide): flush against the
//!   bottom of the whole screen; the same work area again moves nothing; a
//!   smaller one (auto-hide off) pulls the panel and the pill in, flush.

use super::*;
use crate::drag::{self, FAKE_POINTER};
use crate::place::Area;
use crate::window::FAKE_SCREEN;
use crate::MenuAction;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{SPI_SETWORKAREA, WM_CAPTURECHANGED, WM_KEYDOWN, WM_SETTINGCHANGE};

const AREA: Area = (0, 0, 1920, 1040);
/// Taskbar auto-hide: the whole screen is the work area (step 98).
const WHOLE: Area = (0, 0, 1920, 1080);
/// Auto-hide off again.
const WITH_TASKBAR: Area = (0, 0, 1920, 1032);
/// Long enough for the pull into the work area (150 ms) and a few frames.
const SETTLED: u64 = 400;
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

fn against_in(edge: Edge, r: Area, area: Area) -> bool {
    match edge {
        Edge::Left => r.0 == area.0,
        Edge::Top => r.1 == area.1,
        Edge::Right => r.2 == area.2,
        Edge::Bottom => r.3 == area.3,
    }
}

fn against(edge: Edge, r: Area) -> bool {
    against_in(edge, r, AREA)
}

fn on_screen_in(r: Area, area: Area) -> bool {
    r.0 >= area.0 && r.1 >= area.1 && r.2 <= area.2 && r.3 <= area.3
}

fn on_screen(r: Area) -> bool {
    on_screen_in(r, AREA)
}

/// How far `r` is inside `edge` (negative: past it).
fn gap(edge: Edge, r: Area) -> i32 {
    match edge {
        Edge::Left => r.0 - AREA.0,
        Edge::Top => r.1 - AREA.1,
        Edge::Right => AREA.2 - r.2,
        Edge::Bottom => AREA.3 - r.3,
    }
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

/// The magnet (8 px) at the made-up screen's scale.
fn magnet() -> i32 {
    let scale = FAKE_SCREEN.with(|f| f.get()).map_or(1.0, |f| f.1);
    (drag::SNAP * scale).round() as i32
}

/// The made-up screen's work area becomes `area`, and the widget's hidden
/// window hears so, as from Windows (SPI_SETWORKAREA).
fn work_area_becomes(area: Area) {
    let scale = FAKE_SCREEN.with(|f| f.get()).map_or(1.0, |f| f.1);
    FAKE_SCREEN.with(|f| f.set(Some((area, scale))));
    match place::screens_window() {
        Some(hwnd) => unsafe {
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            windows::Win32::UI::WindowsAndMessaging::SendMessageW(
                hwnd,
                WM_SETTINGCHANGE,
                Some(WPARAM(SPI_SETWORKAREA.0 as usize)),
                Some(LPARAM(0)),
            );
        },
        None => check(false, "no hidden window for screen changes"),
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
        note(format!("screen {AREA:?} at {}%, magnet {} px", scale * 100.0, (drag::SNAP * scale).round()));
        FAKE_SCREEN.with(|f| f.set(Some((AREA, scale))));
        middle(Which::Panel);
    });
    for edge in EDGES {
        s = edge_case(s, Which::Panel, edge);
    }
    s = magnet_case(s, Which::Panel, Edge::Top);
    s = magnet_case(s, Which::Panel, Edge::Right);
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
    s = magnet_case(s, Which::Pill, Edge::Top);
    s = magnet_case(s, Which::Pill, Edge::Left);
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
    s = s
        .then(700, move || {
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
            begin(98, "The work area changes (taskbar auto-hide)");
        });
    s = work_area_case(s, Which::Panel);
    s = s
        .then(300, || {
            work_area_becomes(AREA);
            middle(Which::Panel);
            pill::collapse(&ui());
        })
        .then(900, || check(pill::folded(), "not collapsed"));
    s = work_area_case(s, Which::Pill);
    s.then(300, || {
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

/// Pushed past `edge`: past it while the button is held; once it is up, on
/// its way back and then right against it, saved there.
fn edge_case(s: Script, which: Which, edge: Edge) -> Script {
    let what = format!("{}, {edge:?}", name(which));
    let held = Rc::new(Cell::new((0, 0)));
    let (h1, h2, h3) = (held.clone(), held.clone(), held);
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
        check(gap(edge, r) < -100, format!("{what}: held back by the edge ({} px inside it)", gap(edge, r)));
        h1.set(at(which));
    })
    // The button still held: the drag's own timer keeps it there.
    .then(100, move || {
        let what = w2;
        check(drag::active(), format!("{what}: drag ended while held"));
        check(at(which) == h2.get(), format!("{what}: moved while held still"));
        let_go(which);
        check(!drag::active(), format!("{what}: drag not ended"));
        // Not a jump: it starts from where it was let go.
        let motion_off = crate::motion::reduce();
        if !motion_off {
            check(drag::settling(), format!("{what}: no pull back"));
            check(at(which) == h3.get(), format!("{what}: jumped back"));
        }
    })
    .then(SETTLED, move || {
        let what = w3;
        check(!drag::settling(), format!("{what}: still moving after {SETTLED} ms"));
        let (r, w) = (visible(which), window_rect(which));
        note(format!("{what}, let go: {r:?}"));
        check(against(edge, r) && on_screen(r), format!("{what}: not against the edge once let go"));
        if which == Which::Pill {
            check(past(edge, w), format!("{what}: the shadow's room does not go past the edge"));
        }
        check(saved_at(which) == Some(at(which)), format!("{what}: not saved ({:?})", saved_at(which)));
        match which {
            Which::Panel => check(!pill::folded() && ui().window().is_visible(), format!("{what}: not the panel")),
            Which::Pill => check(pill::folded() && !ui().window().is_visible(), format!("{what}: the pill opened")),
        }
    })
}

/// Dragged to `gap` px inside `edge` and let go.
fn drop_short_of(which: Which, edge: Edge, gap_px: i32) {
    press_and_move(which, 12.0);
    let r = visible(which);
    let by = gap(edge, r) - gap_px;
    let c = cursor();
    let to = match edge {
        Edge::Left => (c.0 - by, c.1),
        Edge::Top => (c.0, c.1 - by),
        Edge::Right => (c.0 + by, c.1),
        Edge::Bottom => (c.0, c.1 + by),
    };
    move_to(which, to);
    let_go(which);
}

/// The 8 px magnet: let go one pixel short of it, right against the edge;
/// let go on it, it stays.
fn magnet_case(s: Script, which: Which, edge: Edge) -> Script {
    s.then(300, move || middle(which))
        .then(300, move || drop_short_of(which, edge, magnet() - 1))
        .then(SETTLED, move || {
            let what = format!("{}, {} px from {edge:?}", name(which), magnet() - 1);
            let r = visible(which);
            note(format!("{what}: {r:?}"));
            check(gap(edge, r) == 0, format!("{what}: {} px from it, not flush", gap(edge, r)));
            check(saved_at(which) == Some(at(which)), format!("{what}: not saved"));
            middle(which);
        })
        .then(300, move || drop_short_of(which, edge, magnet()))
        .then(SETTLED, move || {
            let what = format!("{}, {} px from {edge:?}", name(which), magnet());
            let r = visible(which);
            note(format!("{what}: {r:?}"));
            check(gap(edge, r) == magnet(), format!("{what}: moved to {} px", gap(edge, r)));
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

/// The capture lost (Alt+Tab, the Windows key) with the button still held,
/// the window past the left edge: as a release, it is pulled in and saved;
/// later moves and the release do nothing.
fn capture_lost(s: Script, which: Which) -> Script {
    s.then(300, move || {
        middle(which);
        press_and_move(which, 12.0);
        move_to(which, beyond(Edge::Left));
        check(gap(Edge::Left, visible(which)) < 0, format!("{}, capture lost: not past the edge", name(which)));
        // To no window: lparam 0.
        with_win(which, |w| crate::window::send(w, WM_CAPTURECHANGED, 0, 0));
    })
    .then(SETTLED, move || {
        let what = name(which);
        check(!drag::active() && !drag::settling(), format!("{what}, capture lost: drag not ended"));
        let there = at(which);
        let r = visible(which);
        check(against(Edge::Left, r) && on_screen(r), format!("{what}, capture lost: not pulled in ({r:?})"));
        let c = cursor();
        move_to(which, (c.0 + 300, c.1));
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
        note(format!("{what}, capture lost: pulled in to {:?}", visible(which)));
    })
}

/// Taskbar auto-hide: the whole screen is the work area. Dragged past the
/// bottom, it ends flush against the screen's bottom, where the taskbar
/// shows. The same work area again: nothing moves. Auto-hide off (a
/// smaller work area): pulled in, flush above the taskbar.
fn work_area_case(s: Script, which: Which) -> Script {
    let kept = Rc::new(Cell::new((0, 0)));
    let (k1, k2) = (kept.clone(), kept);
    s.then(300, move || {
        work_area_becomes(WHOLE);
        middle(which);
    })
    .then(300, move || {
        press_and_move(which, 12.0);
        move_to(which, beyond(Edge::Bottom));
        let_go(which);
    })
    .then(SETTLED, move || {
        let what = format!("{}, auto-hide", name(which));
        let r = visible(which);
        note(format!("{what}: {r:?}"));
        check(against_in(Edge::Bottom, r, WHOLE), format!("{what}: not against the screen's bottom"));
        k1.set(at(which));
        // The same work area (the taskbar shows over it for a moment).
        work_area_becomes(WHOLE);
    })
    .then(300, move || {
        let what = format!("{}, same work area", name(which));
        check(at(which) == k2.get(), format!("{what}: moved"));
        work_area_becomes(WITH_TASKBAR);
    })
    .then(300, move || {
        let what = format!("{}, auto-hide off", name(which));
        let r = visible(which);
        note(format!("{what}: {r:?}"));
        check(
            against_in(Edge::Bottom, r, WITH_TASKBAR) && on_screen_in(r, WITH_TASKBAR),
            format!("{what}: not pulled in flush above the taskbar"),
        );
        match which {
            Which::Panel => check(!pill::folded(), format!("{what}: collapsed")),
            Which::Pill => check(pill::folded(), format!("{what}: opened")),
        }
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
