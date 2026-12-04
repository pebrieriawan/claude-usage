//! `--selftest latency` and `latency-pill`: how long after the input the
//! first frame of a collapse or expand is drawn, and how long it runs.
//!
//! A frame counts when its WM_PAINT is done: the pixels are in the window
//! then (the software renderer blits them there). What the frame shows comes
//! from the animation clock. Windows puts it on the screen at the monitor's
//! next refresh, which is not measured.

use super::*;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, SetWindowLongPtrW, GWLP_WNDPROC, WM_PAINT, WNDPROC,
};

/// How long a finger holds the button of a click.
const HOLD_MS: u64 = 90;
const ROUNDS: usize = 8;
/// One frame at 60 Hz.
const FRAME_MS: f64 = 17.0;

#[derive(Clone, Copy)]
struct Frame {
    at: Instant,
    pill: bool,
    /// Main window: `unfold`; pill: `pill-grow`.
    size: f32,
    /// `unfade` or `pill-fade`.
    fade: f32,
}

thread_local! {
    static HOOKED: RefCell<Vec<(isize, isize, bool)>> = const { RefCell::new(Vec::new()) };
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    /// The button went down, the button went up (of the click that counts).
    static INPUT: Cell<Option<(Instant, Instant)>> = const { Cell::new(None) };
    static RESULTS: RefCell<Vec<Timing>> = const { RefCell::new(Vec::new()) };
}

struct Timing {
    collapse: bool,
    round: usize,
    /// Milliseconds from button down / up to the first frame that moved.
    from_down: f64,
    from_up: f64,
    /// From the first frame that moved to the last.
    span: f64,
    /// Steps of the code, each from the one before.
    steps: Vec<(&'static str, f64)>,
}

unsafe extern "system" fn paints(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some((_, proc, pill)) =
        HOOKED.with(|h| h.borrow().iter().find(|x| x.0 == hwnd.0 as isize).copied())
    else {
        return LRESULT(0);
    };
    let proc: WNDPROC = unsafe { std::mem::transmute(proc) };
    let result = unsafe { CallWindowProcW(proc, hwnd, msg, w, l) };
    if msg == WM_PAINT {
        let at = Instant::now();
        let (size, fade) = if pill {
            let p = pill_window();
            let c = p.global::<Clock>();
            (c.get_pill_grow(), c.get_pill_fade())
        } else {
            let ui = ui();
            let c = ui.global::<Clock>();
            (c.get_unfold(), c.get_unfade())
        };
        FRAMES.with(|f| f.borrow_mut().push(Frame { at, pill, size, fade }));
    }
    result
}

fn hook(win: &slint::Window, pill: bool) {
    let Some(hwnd) = crate::window::hwnd(win) else {
        check(false, "no native window to watch");
        return;
    };
    // Known before Windows can call it.
    HOOKED.with(|h| h.borrow_mut().push((hwnd.0 as isize, 0, pill)));
    let before = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, paints as *const () as isize) };
    HOOKED.with(|h| h.borrow_mut().last_mut().unwrap().1 = before);
}

fn clear() {
    FRAMES.with(|f| f.borrow_mut().clear());
    let _ = motion::record::take_marks();
    let _ = motion::record::take();
}

/// Works out one collapse or expand from its frames.
fn measure(collapse: bool, round: usize) {
    let Some((down, up)) = INPUT.with(|i| i.take()) else { return };
    let frames = FRAMES.with(|f| std::mem::take(&mut *f.borrow_mut()));
    let ms = |from: Instant, to: Instant| {
        if to >= from {
            (to - from).as_secs_f64() * 1000.0
        } else {
            -((from - to).as_secs_f64() * 1000.0)
        }
    };
    let moved = |f: &&Frame| {
        f.at > down
            && !f.pill
            && if collapse { f.size < 0.999 } else { f.size > 0.001 && f.fade > 0.0 }
    };
    let Some(first) = frames.iter().find(moved).copied() else {
        check(false, format!("round {round}: no frame of the animation"));
        return;
    };
    // Collapse: until the pill is in. Expand: until the panel is.
    let last = frames
        .iter()
        .find(|f| f.at >= first.at && f.pill == collapse && f.size >= 0.9999)
        .map_or(first.at, |f| f.at);
    let mut steps = Vec::new();
    // A double-click starts when the button goes down the second time, a
    // click when it comes up.
    let mut before = if collapse { down } else { up };
    for (what, at) in motion::record::take_marks() {
        steps.push((what, ms(before, at)));
        before = at;
    }
    steps.push(("first frame", ms(before, first.at)));
    let t = Timing {
        collapse,
        round,
        from_down: ms(down, first.at),
        from_up: ms(up, first.at),
        span: ms(first.at, last),
        steps,
    };
    RESULTS.with(|r| r.borrow_mut().push(t));
}

fn report() {
    let _ = motion::record::take();
    RESULTS.with(|r| {
        let r = r.borrow();
        for collapse in [true, false] {
            begin(
                if collapse { 50 } else { 51 },
                if collapse { "Collapse (double-click)" } else { "Expand (click on the pill)" },
            );
            let all: Vec<&Timing> = r.iter().filter(|t| t.collapse == collapse).collect();
            for t in &all {
                let steps: Vec<String> = t.steps.iter().map(|(w, ms)| format!("{w} {ms:.1}")).collect();
                note(format!(
                    "{}: first frame {:.1} ms after down, {:.1} ms after up; runs {:.0} ms [{}]",
                    t.round,
                    t.from_down,
                    t.from_up,
                    t.span,
                    steps.join(", ")
                ));
            }
            let stat = |f: fn(&Timing) -> f64| {
                let mut v: Vec<f64> = all.iter().map(|t| f(t)).collect();
                v.sort_by(f64::total_cmp);
                match v.len() {
                    0 => "none".into(),
                    n => format!("median {:.1}, max {:.1}", v[n / 2], v[n - 1]),
                }
            };
            note(format!("after down: {} ms", stat(|t| t.from_down)));
            note(format!("after up: {} ms", stat(|t| t.from_up)));
            note(format!("runs: {} ms", stat(|t| t.span)));
            for t in &all {
                let wait = if collapse { t.from_down } else { t.from_up };
                check(wait <= FRAME_MS, format!("round {}: first frame after {wait:.1} ms", t.round));
            }
        }
    });
    finish();
}

fn collapse_round(s: Script, round: usize) -> Script {
    let down = Rc::new(Cell::new(Instant::now()));
    let down2 = down.clone();
    s.then(1500, || click(ui().window(), EMPTY))
        .then(100, move || {
            clear();
            down.set(Instant::now());
            press(ui().window(), EMPTY);
        })
        .then(HOLD_MS, move || {
            INPUT.with(|i| i.set(Some((down2.get(), Instant::now()))));
            release(ui().window(), EMPTY);
        })
        .then(900, move || {
            check(pill::folded(), "not collapsed");
            measure(true, round);
            leave(ui().window());
        })
}

fn expand_round(s: Script, round: usize) -> Script {
    let down = Rc::new(Cell::new(Instant::now()));
    let down2 = down.clone();
    s.then(1500, move || {
        clear();
        down.set(Instant::now());
        press(pill_window().window(), PILL);
    })
    .then(HOLD_MS, move || {
        INPUT.with(|i| i.set(Some((down2.get(), Instant::now()))));
        release(pill_window().window(), PILL);
    })
    .then(900, move || {
        check(!pill::folded(), "not expanded");
        measure(false, round);
        leave(pill_window().window());
    })
}

pub fn run() {
    let mut s = Script::new().then(1500, || {
        begin(49, "Watch the windows");
        hook(ui().window(), false);
        hook(pill_window().window(), true);
    });
    let from_pill = mode() == Mode::LatencyPill;
    for round in 1..=ROUNDS {
        if from_pill {
            s = collapse_round(expand_round(s, round), round);
        } else {
            s = expand_round(collapse_round(s, round), round);
        }
    }
    s.then(1500, report).play();
}
