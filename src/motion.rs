//! The animation clock, the easing curves and Windows' reduce-motion
//! setting.
//!
//! Slint asks for an animation with `Clock.run(channel, from, to, span,
//! delay, curve)` (ui/theme.slint). This module eases it here, in Rust, and
//! a timer writes each running channel's value into the window's `Clock`
//! global every 1/60 s. Once every channel and hover fade has ended the
//! timer stops: no timer, no redraw and no CPU while nothing moves. Both
//! windows share the timer and the time base.
//!
//! The curves live here because Slint inlines functions: a cubic-bezier
//! solver written as nested Slint functions grew to millions of expression
//! nodes and ran the build out of memory.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

/// 60 frames per second. winit waits with a high-resolution timer, so the
/// period holds.
const FRAME: Duration = Duration::from_micros(16_667);

/// Channels of `Clock` (global `Channel` in ui/theme.slint).
pub const CHANNELS: usize = 11;
pub const MENU_FADE: i32 = 5;
pub const PANEL_GROW: i32 = 10;

/// Easing curves (global `Curve` in ui/theme.slint).
/// 0 (and any number not listed) is CSS `ease`.
pub mod curve {
    /// cubic-bezier(.2, .8, .2, 1).
    pub const SNAPPY: i32 = 1;
    /// CSS `ease-in`.
    pub const ACCELERATE: i32 = 2;
    /// Ease-out cubic.
    pub const OUT_CUBIC: i32 = 3;
    pub const LINEAR: i32 = 4;
}

/// CSS cubic-bezier(x1, y1, x2, y2) at progress `x` (0–1).
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let coord = |a: f32, b: f32, t: f32| {
        let u = 1.0 - t;
        3.0 * a * u * u * t + 3.0 * b * u * t * t + t * t * t
    };
    // Bisection: the x coordinate only grows with t for every curve used.
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if coord(x1, x2, mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    coord(y1, y2, (lo + hi) / 2.0)
}

/// Eased value of linear progress `x` (0–1) along `curve`.
pub fn ease(curve: i32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    match curve {
        curve::SNAPPY => bezier(0.2, 0.8, 0.2, 1.0, x),
        curve::ACCELERATE => bezier(0.42, 0.0, 1.0, 1.0, x),
        curve::OUT_CUBIC => 1.0 - (1.0 - x).powi(3),
        curve::LINEAR => x,
        // 0: CSS `ease`.
        _ => bezier(0.25, 0.1, 0.25, 1.0, x),
    }
}

/// One running animation of a channel.
#[derive(Clone, Copy)]
struct Run {
    from: f32,
    to: f32,
    /// Milliseconds on the clock (delay included).
    start: i64,
    span: i64,
    curve: i32,
}

impl Run {
    /// Value at `now`, and whether the run is over.
    fn at(&self, now: i64) -> (f32, bool) {
        let x = ((now - self.start) as f32 / self.span as f32).clamp(0.0, 1.0);
        let v = self.from + (self.to - self.from) * ease(self.curve, x);
        (v, now >= self.start + self.span)
    }
}

/// What the driver needs from a window's `Clock` global. Each returns
/// `None` once the window is gone.
pub struct Access {
    pub set: Box<dyn Fn(usize, f32) -> Option<()>>,
    pub get: Box<dyn Fn(usize) -> Option<f32>>,
    /// Sets `Clock.now` (hover fades) and returns `Clock.until`.
    pub tick: Box<dyn Fn(i64) -> Option<i64>>,
}

struct Window {
    access: Rc<Access>,
    runs: [Option<Run>; CHANNELS],
}

struct Driver {
    epoch: Instant,
    /// Tests set the time by hand.
    fake_now: Option<i64>,
    windows: Vec<Window>,
    /// Work for a later moment of the clock (`after`).
    later: Vec<(i64, Box<dyn FnOnce()>)>,
    timer: slint::Timer,
}

thread_local! {
    static DRIVER: RefCell<Driver> = RefCell::new(Driver {
        epoch: Instant::now(),
        fake_now: None,
        windows: Vec::new(),
        later: Vec::new(),
        timer: slint::Timer::default(),
    });
    /// See `since`.
    static SINCE: Cell<Option<i64>> = const { Cell::new(None) };
}

/// The animation clock, in milliseconds.
pub fn now_ms() -> i64 {
    DRIVER.with(|d| {
        let d = d.borrow();
        d.fake_now
            .unwrap_or_else(|| d.epoch.elapsed().as_millis() as i64)
    })
}

/// Adds a window's clock; returns its id for `run`. UI thread only. Use
/// the `wire!` macro, which also connects the callbacks.
pub fn add(access: Access) -> usize {
    DRIVER.with(|d| {
        let mut d = d.borrow_mut();
        d.windows.push(Window {
            access: Rc::new(access),
            runs: [None; CHANNELS],
        });
        d.windows.len() - 1
    })
}

/// Animations that `f` starts began at `start`, when the input came: what
/// had to be done first is part of them, and their first frame moves already.
pub fn since(start: i64, f: impl FnOnce()) {
    SINCE.with(|s| s.set(Some(start)));
    f();
    SINCE.with(|s| s.set(None));
}

/// `Clock.run()`: animates `channel` of window `id` from `from` (negative:
/// where it is now) to `to` over `span` ms after `delay` ms, along `curve`.
/// Under reduce motion, or with no span, the channel jumps to `to`.
pub fn run(id: usize, channel: usize, from: f32, to: f32, span: i64, delay: i64, curve: i32) {
    if channel >= CHANNELS {
        return;
    }
    let Some(access) = DRIVER.with(|d| d.borrow().windows.get(id).map(|w| w.access.clone()))
    else {
        return;
    };
    if span <= 0 || reduce() {
        DRIVER.with(|d| d.borrow_mut().windows[id].runs[channel] = None);
        let _ = (access.set)(channel, to);
        return;
    }
    let from = if from < 0.0 {
        (access.get)(channel).unwrap_or(to)
    } else {
        from
    };
    #[cfg(feature = "selftest")]
    record::animated();
    let now = now_ms();
    let run = Run {
        from,
        to,
        start: SINCE.with(|s| s.get()).unwrap_or(now) + delay,
        span,
        curve,
    };
    DRIVER.with(|d| d.borrow_mut().windows[id].runs[channel] = Some(run));
    let _ = (access.set)(channel, if run.start < now { run.at(now).0 } else { from });
    start_timer();
}

/// Runs `f` once the animation clock is `ms` further: at the end of an
/// animation started now. At once under reduce motion.
pub fn after(ms: i64, f: impl FnOnce() + 'static) {
    if reduce() {
        slint::Timer::single_shot(Duration::ZERO, f);
        return;
    }
    let due = SINCE.with(|s| s.get()).unwrap_or_else(now_ms) + ms;
    DRIVER.with(|d| d.borrow_mut().later.push((due, Box::new(f))));
    start_timer();
}

/// One frame: every running channel and hover clock to the time now.
/// True while something still moves.
pub fn tick() -> bool {
    let now = now_ms();
    // Values to write, collected first: the setters run outside the borrow.
    let mut writes: Vec<(Rc<Access>, usize, f32)> = Vec::new();
    let mut busy = false;
    let accesses: Vec<Rc<Access>> = DRIVER.with(|d| {
        let mut d = d.borrow_mut();
        for w in d.windows.iter_mut() {
            for (channel, slot) in w.runs.iter_mut().enumerate() {
                if let Some(run) = slot {
                    let (v, done) = run.at(now);
                    writes.push((w.access.clone(), channel, v));
                    if done {
                        *slot = None;
                    } else {
                        busy = true;
                    }
                }
            }
        }
        d.windows.iter().map(|w| w.access.clone()).collect()
    });
    for (access, channel, v) in writes {
        let _ = (access.set)(channel, v);
    }
    for access in accesses {
        if let Some(until) = (access.tick)(now) {
            busy |= until > now;
        }
    }
    let due: Vec<(i64, Box<dyn FnOnce()>)> = DRIVER.with(|d| {
        let mut d = d.borrow_mut();
        let (due, later) = d.later.drain(..).partition(|(t, _)| *t <= now);
        d.later = later;
        busy |= !d.later.is_empty();
        due
    });
    for (_, f) in due {
        f();
    }
    // What just ran may have started something.
    busy || DRIVER.with(|d| {
        let d = d.borrow();
        !d.later.is_empty() || d.windows.iter().any(|w| w.runs.iter().any(Option::is_some))
    })
}

fn start_timer() {
    DRIVER.with(|d| {
        let d = d.borrow();
        if !d.timer.running() && d.fake_now.is_none() {
            #[cfg(feature = "selftest")]
            record::skip_next();
            d.timer.start(slint::TimerMode::Repeated, FRAME, || {
                #[cfg(feature = "selftest")]
                record::tick();
                if !tick() {
                    DRIVER.with(|d| d.borrow().timer.stop());
                }
            });
        }
    });
}

/// `Clock.wake()`, for the hover fades: brings `Clock.now` up to date (it
/// stands still while idle) and ticks until they end. The fade that called
/// it sets its end right after, so the timer always starts and its first
/// tick decides whether to go on.
pub fn wake() {
    let now = now_ms();
    let accesses: Vec<Rc<Access>> =
        DRIVER.with(|d| d.borrow().windows.iter().map(|w| w.access.clone()).collect());
    for access in accesses {
        let _ = (access.tick)(now);
    }
    start_timer();
}

/// Self-test (`latency`): notes a moment between an input and the first
/// frame. Nothing in normal builds.
#[inline]
pub fn mark(_what: &'static str) {
    #[cfg(feature = "selftest")]
    record::mark(_what);
}

/// Whether Windows asks for less motion: Settings → Accessibility → Visual
/// effects → Animation effects off (the setting behind the browsers'
/// `prefers-reduced-motion`).
pub fn reduce() -> bool {
    #[cfg(feature = "selftest")]
    if let Some(r) = record::REDUCE.with(|r| r.get()) {
        return r;
    }
    let mut enabled = windows::core::BOOL(1);
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut _ as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && !enabled.as_bool()
}

/// Connects a window's `Clock` and `Motion` globals to the driver; returns
/// its id. `$win`: a reference to a Slint component handle.
macro_rules! wire {
    ($win:expr) => {{
        use slint::ComponentHandle as _;
        let win = $win;
        let weak = win.as_weak();
        let access = $crate::motion::Access {
            set: Box::new({
                let weak = weak.clone();
                move |channel, v| {
                    let w = weak.upgrade()?;
                    let c = w.global::<$crate::Clock>();
                    match channel {
                        0 => c.set_theme(v),
                        1 => c.set_icon(v),
                        2 => c.set_unfold(v),
                        3 => c.set_unfade(v),
                        4 => c.set_menu_grow(v),
                        5 => c.set_menu_fade(v),
                        6 => c.set_pill_grow(v),
                        7 => c.set_pill_fade(v),
                        8 => c.set_chart(v),
                        9 => c.set_chart_t(v),
                        10 => c.set_panel_grow(v),
                        _ => {}
                    }
                    Some(())
                }
            }),
            get: Box::new({
                let weak = weak.clone();
                move |channel| {
                    let w = weak.upgrade()?;
                    let c = w.global::<$crate::Clock>();
                    Some(match channel {
                        0 => c.get_theme(),
                        1 => c.get_icon(),
                        2 => c.get_unfold(),
                        3 => c.get_unfade(),
                        4 => c.get_menu_grow(),
                        5 => c.get_menu_fade(),
                        6 => c.get_pill_grow(),
                        7 => c.get_pill_fade(),
                        8 => c.get_chart(),
                        9 => c.get_chart_t(),
                        10 => c.get_panel_grow(),
                        _ => 0.0,
                    })
                }
            }),
            tick: Box::new({
                let weak = weak.clone();
                move |now| {
                    let w = weak.upgrade()?;
                    let c = w.global::<$crate::Clock>();
                    c.set_now(now);
                    Some(c.get_until())
                }
            }),
        };
        let id = $crate::motion::add(access);
        win.global::<$crate::Clock>()
            .on_run(move |channel, from, to, span, delay, curve| {
                $crate::motion::run(id, channel as usize, from, to, span, delay, curve)
            });
        win.global::<$crate::Clock>()
            .on_wake($crate::motion::wake);
        {
            let weak = weak.clone();
            win.global::<$crate::Motion>().on_refresh(move || {
                if let Some(w) = weak.upgrade() {
                    w.global::<$crate::Motion>()
                        .set_reduce($crate::motion::reduce());
                }
            });
        }
        win.global::<$crate::Motion>()
            .set_reduce($crate::motion::reduce());
        id
    }};
}
pub(crate) use wire;

/// Tests: run the clock by hand at `ms` (no timer).
#[cfg(any(test, feature = "selftest"))]
pub fn set_fake_now(ms: i64) {
    DRIVER.with(|d| d.borrow_mut().fake_now = Some(ms));
}

/// Self-test: stops the clock where it is, to look at single frames; returns
/// its time. `tick` then shows the moment set with `set_fake_now`.
#[cfg(feature = "selftest")]
pub fn freeze() -> i64 {
    let now = now_ms();
    DRIVER.with(|d| d.borrow().timer.stop());
    set_fake_now(now);
    now
}

#[cfg(feature = "selftest")]
pub fn unfreeze() {
    DRIVER.with(|d| d.borrow_mut().fake_now = None);
    start_timer();
}

/// Whether the frame timer runs (something is animating).
#[cfg(any(test, feature = "selftest"))]
pub fn running() -> bool {
    DRIVER.with(|d| d.borrow().timer.running())
}

/// `--selftest` (src/selftest.rs): when each frame ticked, and a reduce
/// motion override that leaves the Windows setting alone.
#[cfg(feature = "selftest")]
pub mod record {
    use std::cell::{Cell, RefCell};
    use std::time::{Duration, Instant};

    thread_local! {
        /// Frame times; `true`: don't count the gap before it.
        static TICKS: RefCell<Vec<(Instant, bool)>> = const { RefCell::new(Vec::new()) };
        static SKIP: Cell<bool> = const { Cell::new(true) };
        /// Animations started (not jumped to their end).
        static ANIMATED: Cell<u32> = const { Cell::new(0) };
        pub static REDUCE: Cell<Option<bool>> = const { Cell::new(None) };
        static MARKS: RefCell<Vec<(&'static str, Instant)>> = const { RefCell::new(Vec::new()) };
    }

    pub fn mark(what: &'static str) {
        MARKS.with(|m| m.borrow_mut().push((what, Instant::now())));
    }

    pub fn take_marks() -> Vec<(&'static str, Instant)> {
        MARKS.with(|m| std::mem::take(&mut *m.borrow_mut()))
    }

    pub fn tick() {
        TICKS.with(|t| t.borrow_mut().push((Instant::now(), SKIP.with(|s| s.replace(false)))));
    }

    /// The next gap is not a frame: the timer was off, or the test itself
    /// spent time (a snapshot).
    pub fn skip_next() {
        SKIP.with(|s| s.set(true));
    }

    pub(super) fn animated() {
        ANIMATED.with(|a| a.set(a.get() + 1));
    }

    /// Frame gaps since the last call, and animations started.
    pub fn take() -> (Vec<Duration>, u32) {
        let ticks = TICKS.with(|t| std::mem::take(&mut *t.borrow_mut()));
        let gaps = ticks
            .windows(2)
            .filter(|w| !w[1].1)
            .map(|w| w[1].0 - w[0].0)
            .collect();
        skip_next();
        (gaps, ANIMATED.with(|a| a.replace(0)))
    }

    pub fn set_reduce(r: Option<bool>) {
        REDUCE.with(|c| c.set(r));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_and_end() {
        for c in 0..=4 {
            assert!(ease(c, 0.0).abs() < 1e-4, "curve {c} at 0");
            assert!((ease(c, 1.0) - 1.0).abs() < 1e-4, "curve {c} at 1");
        }
    }

    #[test]
    fn curves_match_css() {
        // Browser values of the same curves at 50 %.
        assert!((ease(0, 0.5) - 0.8024).abs() < 0.002);
        assert!((ease(curve::ACCELERATE, 0.5) - 0.3153).abs() < 0.002);
        assert!((ease(curve::OUT_CUBIC, 0.5) - 0.875).abs() < 1e-4);
        // Snappy is far along early, as in the design.
        assert!(ease(curve::SNAPPY, 0.25) > 0.6);
    }

    #[test]
    fn curves_never_go_back() {
        for c in 0..=4 {
            let mut last = 0.0;
            for i in 0..=100 {
                let v = ease(c, i as f32 / 100.0);
                assert!(v + 1e-4 >= last, "curve {c} at {i}");
                last = v;
            }
        }
    }

    #[test]
    fn run_from_where_it_is() {
        let r = Run {
            from: 0.25,
            to: 1.0,
            start: 100,
            span: 200,
            curve: curve::LINEAR,
        };
        assert_eq!(r.at(50), (0.25, false));
        assert_eq!(r.at(200), (0.625, false));
        assert_eq!(r.at(300), (1.0, true));
    }
}
