//! Steps 93-94 of `--selftest look`:
//! the corner that collapse
//! and expand turn about, and the panel and the pill right against every edge
//! of the screen.
//!
//! On `look`'s made-up screen (`ROOMY`, 1920 × 1040), at the scale of the
//! real monitor: Windows draws the pill at that scale whatever the made-up
//! screen says (the panel takes the widget's own, src/scale.rs). No OS input:
//! the windows are put where a drag could leave them, and collapse and
//! expand are called as the double-click and the click call them. Frames
//! are looked at with the animation clock stopped (`motion::freeze`), in the
//! windows' own pixels (`take_snapshot`).

use super::look::ROOMY;
use super::*;
use crate::place::{self, Area, Corner};
use crate::window::FAKE_SCREEN;

const AREA: Area = ROOMY.0;

/// The four corners, as pill-anchor.png shows two of them.
const CORNERS: [Corner; 4] = [
    Corner { left: false, bottom: false },
    Corner { left: false, bottom: true },
    Corner { left: true, bottom: true },
    Corner { left: true, bottom: false },
];

/// The panel on the screen: left, top, right, bottom.
fn panel() -> Area {
    let w = ui();
    let (p, s) = (w.window().position(), w.window().size());
    (p.x, p.y, p.x + s.width as i32, p.y + s.height as i32)
}

/// The pill window on the screen, shadow included.
fn pill_window_rect() -> Area {
    let w = pill_window();
    let (p, s) = (w.window().position(), w.window().size());
    (p.x, p.y, p.x + s.width as i32, p.y + s.height as i32)
}

/// `r` moved so its top-left corner is at (0, 0) of `of`.
fn within(r: Area, of: Area) -> Area {
    (r.0 - of.0, r.1 - of.1, r.2 - of.0, r.3 - of.1)
}

/// The pixels of the window that are not see-through (the shadows are
/// fainter than this): left, top, right, bottom in the window.
fn drawn(win: &slint::Window) -> Option<Area> {
    motion::record::skip_next();
    let b = win.take_snapshot().ok()?;
    let w = b.width() as i32;
    let mut r: Option<Area> = None;
    for (i, p) in b.as_slice().iter().enumerate() {
        if p.a < 30 {
            continue;
        }
        let (x, y) = (i as i32 % w, i as i32 / w);
        r = Some(match r {
            None => (x, y, x + 1, y + 1),
            Some(a) => (a.0.min(x), a.1.min(y), a.2.max(x + 1), a.3.max(y + 1)),
        });
    }
    r
}

/// Checks that what the window shows is smaller than `full` (in the
/// window) and still at its corner `c`: it grows or shrinks about it.
fn about_corner(what: &str, win: &slint::Window, full: Area, c: Corner) {
    let Some(d) = drawn(win) else {
        check(false, format!("{what}: nothing drawn"));
        return;
    };
    let near = |a: i32, b: i32| (a - b).abs() <= 2;
    let x = if c.left { near(d.0, full.0) } else { near(d.2, full.2) };
    let y = if c.bottom { near(d.3, full.3) } else { near(d.1, full.1) };
    let smaller = d.2 - d.0 < full.2 - full.0 - 4 && d.3 - d.1 < full.3 - full.1 - 2;
    note(format!("{what}: drawn {d:?} of {full:?}"));
    check(x && y, format!("{what}: not at the {} corner", c.name()));
    check(smaller, format!("{what}: not scaled"));
}

pub fn run(s: Script) -> Script {
    let mut s = s.then(300, || {
        begin(93, "Collapse and expand about the nearest corner");
        let scale = pill_window().window().scale_factor();
        note(format!("screen {AREA:?} at {}%", scale * 100.0));
        FAKE_SCREEN.with(|f| f.set(Some((AREA, scale))));
        place::fit_main(&ui());
    });
    for c in CORNERS {
        s = corner(s, c);
    }
    edges(s)
}

/// 93. The panel right in corner `c`: it shrinks into that corner, the pill
/// grows there, and the panel grows out of it again.
fn corner(s: Script, c: Corner) -> Script {
    let name = c.name();
    let clock = Rc::new(Cell::new(0i64));
    let (k1, k2, k3, k4) = (clock.clone(), clock.clone(), clock.clone(), clock);
    let flush = move || {
        let s = ui().window().size();
        place::top_left(place::point(AREA, c), (s.width as i32, s.height as i32), c)
    };
    s.then(300, move || {
        let (x, y) = flush();
        put(x, y);
        place::fit_main(&ui());
    })
    .then(300, move || {
        let (x, y) = flush();
        let at = ui().window().position();
        check((at.x, at.y) == (x, y), format!("{name}: panel at {at:?}, not against the edges at ({x}, {y})"));
        let _ = motion::record::take();
        k1.set(motion::freeze());
        pill::collapse(&ui());
    })
    .then(60, move || {
        let t = k2.get();
        // Still opaque enough to see (it fades out in 240 ms).
        motion::set_fake_now(t + 100);
        motion::tick();
        let s = ui().window().size();
        about_corner(&format!("{name}: panel at 100 ms"), ui().window(), (0, 0, s.width as i32, s.height as i32), c);
        // The pill starts 120 ms late and is almost whole at 250 ms.
        motion::set_fake_now(t + 180);
        motion::tick();
        let full = within(pill::rect().unwrap_or_default(), pill_window_rect());
        about_corner(&format!("{name}: pill at 180 ms"), pill_window().window(), full, c);
        motion::set_fake_now(t + 500);
        motion::tick();
        motion::unfreeze();
    })
    .then(600, move || {
        check(pill::folded() && !ui().window().is_visible(), format!("{name}: not collapsed"));
        let r = pill::rect().unwrap_or_default();
        let w = pill_window_rect();
        note(format!("{name}: pill {r:?}, its window {w:?}"));
        check(pill::corner() == c, format!("{name}: pill's corner is {}", pill::corner().name()));
        check(
            place::point(r, c) == place::point(AREA, c),
            format!("{name}: pill not in the screen's corner ({:?})", place::point(AREA, c)),
        );
        // The shadow goes past the edge.
        let out_x = if c.left { w.0 < AREA.0 } else { w.2 > AREA.2 };
        let out_y = if c.bottom { w.3 > AREA.3 } else { w.1 < AREA.1 };
        check(out_x && out_y, format!("{name}: the pill's window ends at the screen's edge"));
        let saved = saved();
        let at = pill_window().window().position();
        check(
            saved.pill == Some(settings::Position { x: at.x, y: at.y }) && saved.pill_left == c.left,
            format!("{name}: pill saved as {:?}, left {}", saved.pill, saved.pill_left),
        );
        snap(&format!("93-pill-{}", name.replace(' ', "-")), pill_window().window());
        k3.set(motion::freeze());
        pill::expand(&ui());
    })
    .then(150, move || {
        let t = k4.get();
        motion::set_fake_now(t + 80);
        motion::tick();
        let full = within(pill::rect().unwrap_or_default(), pill_window_rect());
        about_corner(&format!("{name}: pill at 80 ms of the expand"), pill_window().window(), full, c);
        motion::set_fake_now(t + 190);
        motion::tick();
        let s = ui().window().size();
        about_corner(&format!("{name}: panel at 190 ms of the expand"), ui().window(), (0, 0, s.width as i32, s.height as i32), c);
        // At 380 ms the charts start over.
        motion::set_fake_now(t + 379);
        motion::tick();
        motion::unfreeze();
    })
    .then(1500, move || {
        check(!pill::folded() && ui().window().is_visible(), format!("{name}: not expanded"));
        let p = panel();
        let (x, y) = flush();
        note(format!("{name}: panel opened at {p:?}"));
        check((p.0, p.1) == (x, y), format!("{name}: panel opened at ({}, {}), not ({x}, {y})", p.0, p.1));
        check_inside(&format!("{name}: opened"));
    })
}

/// 94. Right against each edge, the panel and the pill (not their windows'
/// shadow room); the panel moved to fit on the screen, and the pill back at
/// its own place after the next collapse.
fn edges(s: Script) -> Script {
    let mut s = s.then(300, || {
        begin(94, "Against every edge of the screen");
        put(800, 100);
        place::fit_main(&ui());
    });
    // The panel dropped past each edge, and right on it.
    let panel_at: [(&'static str, fn(Area) -> (i32, i32), fn(Area) -> bool); 5] = [
        ("left", |_| (AREA.0 - 40, 100), |p| p.0 == AREA.0),
        ("top", |_| (800, AREA.1 - 40), |p| p.1 == AREA.1),
        ("right", |p| (AREA.2 - (p.2 - p.0) + 40, 100), |p| p.2 == AREA.2),
        ("bottom", |p| (800, AREA.3 - (p.3 - p.1) + 40), |p| p.3 == AREA.3),
        ("on the edge", |_| (AREA.0, AREA.1), |p| (p.0, p.1) == (AREA.0, AREA.1)),
    ];
    for (name, to, ok) in panel_at {
        s = s
            .then(200, move || {
                let (x, y) = to(panel());
                put(x, y);
                place::fit_main(&ui());
            })
            .then(200, move || {
                let p = panel();
                note(format!("panel, {name}: {p:?}"));
                check(ok(p), format!("panel not against the {name} edge: {p:?}"));
                check_inside(&format!("panel, {name}"));
            });
    }
    s = s
        .then(200, || {
            put(800, 300);
            place::fit_main(&ui());
        })
        .then(300, || pill::collapse(&ui()))
        .then(800, || check(pill::folded(), "not collapsed"));
    // The pill dropped past each edge, through what the end of a drag does
    // (src/selftest/dragging.rs drags it).
    let pill_at: [(&'static str, fn(Area) -> (i32, i32), fn(Area) -> bool, fn(Area) -> bool); 4] = [
        ("left", |_| (AREA.0 - 30, 500), |r| r.0 == AREA.0, |w| w.0 < AREA.0),
        ("top", |_| (900, AREA.1 - 30), |r| r.1 == AREA.1, |w| w.1 < AREA.1),
        ("right", |r| (AREA.2 - (r.2 - r.0) + 30, 500), |r| r.2 == AREA.2, |w| w.2 > AREA.2),
        ("bottom", |r| (900, AREA.3 - (r.3 - r.1) + 30), |r| r.3 == AREA.3, |w| w.3 > AREA.3),
    ];
    for (name, to, ok, shadow_out) in pill_at {
        s = s
            .then(200, move || {
                pill::put(to(pill::rect().unwrap_or_default()));
                place::dropped(pill::save_pill_position);
            })
            .then(400, move || {
                let (r, w) = (pill::rect().unwrap_or_default(), pill_window_rect());
                note(format!("pill, {name}: {r:?}, its window {w:?}"));
                check(ok(r), format!("pill not against the {name} edge"));
                check(shadow_out(w), format!("pill, {name}: its shadow does not go past the edge"));
                let at = pill_window().window().position();
                check(saved().pill == Some(settings::Position { x: at.x, y: at.y }), format!("pill, {name}: not saved"));
                check_inside(&format!("pill, {name}"));
            });
    }
    // Just below the middle of the left edge: the bottom-left corner, and
    // not enough room above it for the panel, which moves down to the top.
    const LOW: (i32, i32) = (AREA.0, (AREA.1 + AREA.3) / 2 + 10);
    let before = Rc::new(Cell::new((0, 0, 0, 0)));
    let (b1, b2) = (before.clone(), before);
    s.then(200, || {
        pill::put(LOW);
        place::dropped(pill::save_pill_position);
    })
    .then(400, move || {
        let r = pill::rect().unwrap_or_default();
        b1.set(r);
        let (at, c) = pill::opens_from().unwrap_or_default();
        let high = place::main_size(&ui(), ui().window().scale_factor()).1;
        note(format!("pill {r:?}: opens from {} at {at:?}; the panel is {high} px high", c.name()));
        check(c == Corner { left: true, bottom: true }, "not the bottom-left corner");
        check(at.1 - AREA.1 < high, "the panel would fit above the pill");
        pill::expand(&ui());
    })
    .then(1500, || {
        let p = panel();
        note(format!("panel moved to fit: {p:?}"));
        check((p.0, p.1) == (AREA.0, AREA.1), "panel not moved up to the top-left corner");
        check_inside("panel moved to fit");
        pill::collapse(&ui());
    })
    .then(900, move || {
        let r = pill::rect().unwrap_or_default();
        note(format!("pill back at {r:?}, was at {:?}", b2.get()));
        check(pill::folded(), "not collapsed");
        check(r == b2.get(), "pill not back at its own place");
        check((r.0, r.1) == LOW, "pill moved");
        pill::expand(&ui());
    })
    .then(1500, || {
        check(!pill::folded(), "not expanded");
        FAKE_SCREEN.with(|f| f.set(Some(ROOMY)));
        put(900, 100);
        place::fit_main(&ui());
    })
}
