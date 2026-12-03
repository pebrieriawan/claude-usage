//! `--selftest [steps|resume|cpu]`: the manual test,
//! run by the app on itself. Cargo feature `selftest`; not in
//! normal builds.
//!
//! Each step drives the widget through the same handlers as a real user:
//! pointer events go to the widget's own windows with
//! `Window::dispatch_event` (Slint's input path, not OS input; no other
//! window gets any). Only the native window move of a pill drag, which
//! Windows runs, is stood in for. Each step saves PNGs of the widget's
//! windows, rendered by Slint's software renderer itself
//! (`take_snapshot`, no screen capture), and the frame times of its
//! animations, to `target/selftest/`.
//!
//! - `steps`: steps 1–7 (charts, hover, theme, menu, collapse, pill drag and
//!   click, collapse before exit), then exits.
//! - `resume`: run next: step 7 (the pill is back where it was) and step 8
//!   (reduce motion, by an override; the Windows setting is left alone).
//! - `cpu`: switches the theme every 500 ms for 20 s, to measure CPU from
//!   outside.
//! - `realtime` (steps 10–20): the real data path (file watcher,
//!   bridge, countdown timer) on a made-up Claude folder in
//!   `target/selftest/realtime`: lines appended to the history and
//!   `limits.json` written by the real `claude-usage-bridge.exe` must show
//!   within a second; the countdown, the resets and the green line are
//!   timed.
//! - `live` (step 21): watches the real `~/.claude/projects`
//!   (read only) for `SELFTEST_LIVE_SECS` seconds (default 60) while
//!   Claude Code is used, and times every batch of new lines from the
//!   file's write to the window.
//!
//! Choices are saved in `target/selftest/appdir` (`CLAUDE_USAGE_DIR`); the
//! Run entry in the registry is never touched. The data is the "Main"
//! demo's (`--demo main`), except for `realtime` and `live`, whose app
//! folders are `target/selftest/{realtime,live}/appdir`.

use crate::{app, motion, pill, AppWindow, Clock, PillWindow, Tab, Theme};
use claude_usage::settings::{self, Settings, ThemeMode};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalPosition, Timer};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Steps,
    Resume,
    Cpu,
    Realtime,
    Live,
}

impl Mode {
    /// Runs on files through the watcher, not on the demo data.
    pub fn real_files(self) -> bool {
        matches!(self, Mode::Realtime | Mode::Live)
    }
}

// Places in the main window (logical pixels, ui/app.slint layout).
const MOON: (f32, f32) = (312.0, 36.0);
const MORE: (f32, f32) = (346.0, 36.0);
const USAGE_TAB: (f32, f32) = (107.0, 84.0);
const STATS_TAB: (f32, f32) = (276.0, 84.0);
const RANGE: (f32, f32) = (313.0, 350.0);
const MODEL_ROW: (f32, f32) = (185.0, 517.0);
/// Inside the session card, no control of its own.
const EMPTY: (f32, f32) = (32.0, 200.0);
const OUTSIDE_MENU: (f32, f32) = (40.0, 600.0);
/// Middle of the pill (pill window, ui/pill.slint).
const PILL: (f32, f32) = (115.0, 33.0);
/// How far the stand-in native move takes the pill, physical pixels.
const DRAG_BY: (i32, i32) = (-160, 140);

struct Step {
    num: u32,
    name: &'static str,
    pass: bool,
    notes: Vec<String>,
    pngs: Vec<String>,
}

thread_local! {
    static MODE: Cell<Option<Mode>> = const { Cell::new(None) };
    static STEPS: RefCell<Vec<Step>> = const { RefCell::new(Vec::new()) };
    /// The report was written and every step passed.
    static PASSED: Cell<bool> = const { Cell::new(false) };
}

pub fn active() -> bool {
    MODE.with(|m| m.get().is_some())
}

fn mode() -> Mode {
    MODE.with(|m| m.get()).unwrap_or(Mode::Steps)
}

/// `target/selftest`.
pub fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("selftest")
}

fn settings_path() -> PathBuf {
    dir().join("appdir").join(settings::FILE_NAME)
}

fn saved() -> Settings {
    Settings::load(&settings_path()).unwrap_or_default()
}

/// Before the window opens: the settings folder, fresh except for
/// `resume`. `None`: unknown mode.
pub fn prepare(arg: Option<&str>) -> Option<Mode> {
    let mode = match arg {
        None | Some("steps") => Mode::Steps,
        Some("resume") => Mode::Resume,
        Some("cpu") => Mode::Cpu,
        Some("realtime") => Mode::Realtime,
        Some("live") => Mode::Live,
        _ => return None,
    };
    if mode.real_files() {
        prepare_files(mode)?;
        MODE.with(|m| m.set(Some(mode)));
        return Some(mode);
    }
    let app = dir().join("appdir");
    std::env::set_var("CLAUDE_USAGE_DIR", &app);
    if mode == Mode::Steps {
        let _ = std::fs::remove_dir_all(dir());
    }
    if mode != Mode::Resume {
        let _ = std::fs::remove_dir_all(&app);
        std::fs::create_dir_all(&app).ok()?;
        let s = Settings {
            launch_at_startup: false,
            ..Default::default()
        };
        s.save(&settings_path()).ok()?;
    }
    MODE.with(|m| m.set(Some(mode)));
    Some(mode)
}

pub fn exit_code(opened: bool) -> i32 {
    if opened && PASSED.with(|p| p.get()) {
        0
    } else {
        1
    }
}

fn ui() -> AppWindow {
    crate::ui().expect("main window")
}

fn pill_window() -> PillWindow {
    pill::pill().expect("pill window")
}

// --- Input, through Slint's own event path ------------------------------

fn pos(at: (f32, f32)) -> LogicalPosition {
    LogicalPosition::new(at.0, at.1)
}

fn hover(win: &slint::Window, at: (f32, f32)) {
    win.dispatch_event(WindowEvent::PointerMoved { position: pos(at) });
}

fn press(win: &slint::Window, at: (f32, f32)) {
    hover(win, at);
    win.dispatch_event(WindowEvent::PointerPressed {
        position: pos(at),
        button: PointerEventButton::Left,
    });
}

fn release(win: &slint::Window, at: (f32, f32)) {
    win.dispatch_event(WindowEvent::PointerReleased {
        position: pos(at),
        button: PointerEventButton::Left,
    });
}

fn click(win: &slint::Window, at: (f32, f32)) {
    press(win, at);
    release(win, at);
}

fn double_click(win: &slint::Window, at: (f32, f32)) {
    click(win, at);
    click(win, at);
}

fn leave(win: &slint::Window) {
    win.dispatch_event(WindowEvent::PointerExited);
}

// --- Report -------------------------------------------------------------

fn begin(num: u32, name: &'static str) {
    let _ = motion::record::take();
    STEPS.with(|s| {
        s.borrow_mut().push(Step {
            num,
            name,
            pass: true,
            notes: Vec::new(),
            pngs: Vec::new(),
        })
    });
}

fn with_step(f: impl FnOnce(&mut Step)) {
    STEPS.with(|s| {
        if let Some(step) = s.borrow_mut().last_mut() {
            f(step);
        }
    });
}

fn note(text: String) {
    with_step(|s| s.notes.push(text));
}

fn check(ok: bool, what: impl Into<String>) {
    if !ok {
        let what = what.into();
        with_step(|s| {
            s.pass = false;
            s.notes.push(format!("FAILED: {what}"));
        });
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// Frame gaps of the animation(s) since the last call: at least `min`
/// frames, none over 20 ms, and the frame timer off again.
fn frames(label: &str, min: usize) {
    let (gaps, _) = motion::record::take();
    let ms: Vec<f64> = gaps.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
    let n = ms.len();
    let avg = if n == 0 { 0.0 } else { ms.iter().sum::<f64>() / n as f64 };
    let max = ms.iter().cloned().fold(0.0, f64::max);
    let slow = ms.iter().filter(|&&m| m > 20.0).count();
    note(format!(
        "{label}: {n} frames, avg {avg:.1} ms, max {max:.1} ms, {slow} over 20 ms"
    ));
    check(n >= min, format!("{label}: only {n} frames (expected {min}+)"));
    check(slow == 0, format!("{label}: {slow} frames over 20 ms"));
    check(!motion::running(), format!("{label}: frame timer still on"));
}

/// Saves a PNG of `win` (rendered by Slint, not captured from the screen)
/// over a desktop-grey background.
fn snap(name: &str, win: &slint::Window) {
    // The snapshot's own rendering is not a frame of the animation.
    motion::record::skip_next();
    let dark = ui().global::<Theme>().get_dark();
    let bg: [u32; 3] = if dark { [0x12, 0x12, 0x14] } else { [0xE9, 0xE9, 0xEC] };
    let buf = match win.take_snapshot() {
        Ok(b) => b,
        Err(e) => {
            check(false, format!("snapshot {name}: {e}"));
            return;
        }
    };
    let (w, h) = (buf.width(), buf.height());
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for p in buf.as_slice() {
        let a = p.a as u32;
        for (c, b) in [p.r, p.g, p.b].into_iter().zip(bg) {
            rgb.push(((c as u32 * a + b * (255 - a) + 127) / 255) as u8);
        }
    }
    let file = format!("{name}.png");
    let saved = (|| -> Result<(), Box<dyn std::error::Error>> {
        std::fs::create_dir_all(dir())?;
        let out = std::io::BufWriter::new(std::fs::File::create(dir().join(&file))?);
        let mut enc = png::Encoder::new(out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&rgb)?;
        Ok(())
    })();
    match saved {
        Ok(()) => with_step(|s| s.pngs.push(file)),
        Err(e) => check(false, format!("PNG {file}: {e}")),
    }
}

/// Writes `report-<mode>.md` and exits the app like the tray's Exit.
fn finish() {
    let name = match mode() {
        Mode::Steps => "steps",
        Mode::Resume => "resume",
        Mode::Cpu => "cpu",
        Mode::Realtime => "realtime",
        Mode::Live => "live",
    };
    let mut out = format!("# Self-test: {name}\n\n");
    let mut all = true;
    STEPS.with(|s| {
        for step in s.borrow().iter() {
            all &= step.pass;
            let _ = writeln!(
                out,
                "## Step {} {}: {}\n",
                step.num,
                step.name,
                if step.pass { "PASS" } else { "FAIL" }
            );
            for n in &step.notes {
                let _ = writeln!(out, "- {n}");
            }
            if !step.pngs.is_empty() {
                let _ = writeln!(out, "- PNG: {}", step.pngs.join(", "));
            }
            out.push('\n');
        }
    });
    let _ = std::fs::create_dir_all(dir());
    let written = std::fs::write(dir().join(format!("report-{name}.md")), out).is_ok();
    PASSED.with(|p| p.set(all && written));
    crate::exit();
}

// --- Script -------------------------------------------------------------

type Action = Box<dyn FnOnce()>;

enum Item {
    /// Wait, then act.
    After(u64, Action),
    /// Check every 2 ms until `cond` holds or `timeout` passes, then call
    /// `then` with the time it took (`None`: timed out).
    Until {
        timeout: Duration,
        cond: Box<dyn Fn() -> bool>,
        then: Box<dyn FnOnce(Option<Duration>)>,
    },
}

/// Actions on the UI thread, one after the other.
struct Script(VecDeque<Item>);

impl Script {
    fn new() -> Self {
        Script(VecDeque::new())
    }

    fn then(mut self, wait_ms: u64, f: impl FnOnce() + 'static) -> Self {
        self.0.push_back(Item::After(wait_ms, Box::new(f)));
        self
    }

    fn until(
        mut self,
        timeout_ms: u64,
        cond: impl Fn() -> bool + 'static,
        then: impl FnOnce(Option<Duration>) + 'static,
    ) -> Self {
        self.0.push_back(Item::Until {
            timeout: Duration::from_millis(timeout_ms),
            cond: Box::new(cond),
            then: Box::new(then),
        });
        self
    }

    fn play(mut self) {
        let Some(item) = self.0.pop_front() else {
            return;
        };
        match item {
            Item::After(wait, f) => Timer::single_shot(Duration::from_millis(wait), move || {
                f();
                self.play();
            }),
            Item::Until { timeout, cond, then } => {
                let start = Instant::now();
                let timer = Rc::new(Timer::default());
                let keep = timer.clone();
                let mut rest = Some((self, then));
                timer.start(
                    slint::TimerMode::Repeated,
                    Duration::from_millis(2),
                    move || {
                        let done = cond();
                        if !done && start.elapsed() < timeout {
                            return;
                        }
                        keep.stop();
                        if let Some((script, then)) = rest.take() {
                            then(done.then(|| start.elapsed()));
                            script.play();
                        }
                    },
                );
            }
        }
    }
}

/// Runs the chosen mode once the event loop starts.
pub fn start() {
    match mode() {
        Mode::Steps => steps(),
        Mode::Resume => resume(),
        Mode::Cpu => cpu(),
        Mode::Realtime => realtime(),
        Mode::Live => live(),
    }
}

/// Stand-in for the native window move of a pill drag: moves the pill
/// window by `DRAG_BY` once, as Windows would, and notes that it happened.
fn stand_in_drag(dragged: Rc<Cell<bool>>) {
    pill_window().on_start_drag(move |_, _| {
        dragged.set(true);
        let p = pill_window();
        let at = p.window().position();
        p.window()
            .set_position(PhysicalPosition::new(at.x + DRAG_BY.0, at.y + DRAG_BY.1));
    });
}

fn steps() {
    let main_pos = Rc::new(Cell::new(PhysicalPosition::new(0, 0)));
    let pill_before = Rc::new(Cell::new(PhysicalPosition::new(0, 0)));
    let anchor = Rc::new(Cell::new((0, 0)));
    let dragged = Rc::new(Cell::new(false));
    stand_in_drag(dragged.clone());

    let s = Script::new()
        // Let the start-up animation end.
        .then(1500, || {
            let _ = motion::record::take();
        })
        // 1. Charts: Stats tab (heatmap), back to Usage (rings, line chart).
        .then(0, || {
            begin(1, "Charts");
            click(ui().window(), STATS_TAB);
        })
        .then(300, || snap("1-stats-300ms", ui().window()))
        .then(900, || {
            check(ui().get_tab() == Tab::Stats, "Stats tab not open");
            check(near(ui().global::<Clock>().get_chart(), 1.0), "chart not at its end");
            frames("Stats tab", 40);
            snap("1-stats-end", ui().window());
            click(ui().window(), USAGE_TAB);
        })
        .then(300, || snap("1-usage-300ms", ui().window()))
        .then(900, || {
            check(ui().get_tab() == Tab::Usage, "Usage tab not open");
            check(near(ui().global::<Clock>().get_chart(), 1.0), "chart not at its end");
            frames("Usage tab", 40);
            snap("1-usage-end", ui().window());
        })
        // 2. Hover.
        .then(300, || {
            begin(2, "Hover");
            hover(ui().window(), MOON);
        })
        .then(250, || {
            snap("2-hover-theme", ui().window());
            hover(ui().window(), MORE);
        })
        .then(250, || {
            snap("2-hover-menu", ui().window());
            hover(ui().window(), RANGE);
        })
        .then(250, || {
            snap("2-hover-range", ui().window());
            hover(ui().window(), MODEL_ROW);
        })
        .then(250, || {
            snap("2-hover-model", ui().window());
            leave(ui().window());
        })
        .then(300, || frames("hover fades", 25))
        // 3. Theme: to dark and back.
        .then(300, || {
            begin(3, "Theme");
            click(ui().window(), MOON);
        })
        .then(160, || snap("3-theme-160ms", ui().window()))
        .then(440, || {
            let ui = ui();
            check(ui.global::<Theme>().get_dark(), "not dark");
            check(near(ui.global::<Clock>().get_theme(), 1.0), "colours not at dark");
            check(near(ui.global::<Clock>().get_icon(), 1.0), "icon not in");
            check(saved().theme == ThemeMode::Dark, "dark not saved");
            frames("to dark", 20);
            snap("3-theme-dark", ui.window());
            click(ui.window(), MOON);
        })
        .then(600, || {
            let ui = ui();
            check(!ui.global::<Theme>().get_dark(), "not light");
            check(near(ui.global::<Clock>().get_theme(), 0.0), "colours not at light");
            check(saved().theme == ThemeMode::Light, "light not saved");
            frames("to light", 20);
            snap("3-theme-light", ui.window());
            leave(ui.window());
        })
        // 4. ⋮ menu: open, close by a click outside.
        .then(300, || {
            let _ = motion::record::take();
            begin(4, "Menu");
            click(ui().window(), MORE);
        })
        .then(80, || snap("4-menu-80ms", ui().window()))
        .then(320, || {
            let ui = ui();
            let c = ui.global::<Clock>();
            check(ui.get_menu_open(), "menu not open");
            check(near(c.get_menu_fade(), 1.0) && near(c.get_menu_grow(), 1.0), "menu not fully in");
            frames("menu open", 9);
            snap("4-menu-open", ui.window());
            click(ui.window(), OUTSIDE_MENU);
        })
        .then(300, || {
            let ui = ui();
            check(!ui.get_menu_open(), "menu still open");
            check(near(ui.global::<Clock>().get_menu_fade(), 0.0), "menu not faded out");
            frames("menu close", 5);
            snap("4-menu-closed", ui.window());
            leave(ui.window());
        })
        // 5. Collapse by a double-click on the window.
        .then(300, {
            let main_pos = main_pos.clone();
            move || {
                let _ = motion::record::take();
                begin(5, "Collapse");
                main_pos.set(ui().window().position());
                double_click(ui().window(), EMPTY);
            }
        })
        .then(190, || snap("5-collapse-main-190ms", ui().window()))
        .then(150, || snap("5-collapse-pill-340ms", pill_window().window()))
        // The pill's mini rings end last: 120 ms late, 700 ms long.
        .then(600, {
            let main_pos = main_pos.clone();
            move || {
                let ui = ui();
                let p = pill_window();
                check(pill::folded(), "not collapsed");
                check(!ui.window().is_visible(), "main window still shown");
                check(p.window().is_visible(), "pill not shown");
                check(near(ui.global::<Clock>().get_unfold(), 0.0), "panel not folded");
                check(near(p.global::<Clock>().get_pill_grow(), 1.0), "pill not grown");
                let width = ui.window().size().width as i32;
                let want = (main_pos.get().x + width, main_pos.get().y);
                let got = pill::anchor().unwrap_or_default();
                note(format!("pill corner {got:?}, main window's corner {want:?}"));
                check(got == want, "pill not at the main window's top-right corner");
                check(saved().collapsed, "collapsed not saved");
                frames("collapse", 20);
                snap("5-pill", p.window());
                leave(ui.window());
            }
        })
        // 6. Pill: drag (press, move > 4 px, release), then a click.
        .then(300, {
            let pill_before = pill_before.clone();
            move || {
                begin(6, "Pill drag and click");
                let p = pill_window();
                pill_before.set(p.window().position());
                press(p.window(), PILL);
                hover(p.window(), (PILL.0 + 12.0, PILL.1));
            }
        })
        .then(100, || {
            let p = pill_window();
            release(p.window(), (PILL.0 + 12.0, PILL.1));
            // What `after_drag` does once the button is up.
            pill::save_pill_position();
        })
        .then(300, {
            let pill_before = pill_before.clone();
            let anchor = anchor.clone();
            move || {
                let p = pill_window();
                let before = pill_before.get();
                let now = p.window().position();
                check(dragged.get(), "drag not recognised");
                check(pill::folded() && p.window().is_visible(), "drag opened the window");
                check(
                    now == PhysicalPosition::new(before.x + DRAG_BY.0, before.y + DRAG_BY.1),
                    "pill not moved",
                );
                let s = saved().pill;
                check(s.is_some_and(|s| s.x == now.x && s.y == now.y), "pill position not saved");
                note(format!("pill window moved from {before:?} to {now:?}"));
                snap("6-pill-dragged", p.window());
                anchor.set(pill::anchor().unwrap_or_default());
                let _ = motion::record::take();
                click(p.window(), PILL);
            }
        })
        .then(190, || snap("6-expand-190ms", ui().window()))
        .then(1000, move || {
            let ui = ui();
            let p = pill_window();
            check(!pill::folded(), "still collapsed");
            check(ui.window().is_visible(), "main window not shown");
            check(!p.window().is_visible(), "pill still shown");
            check(near(ui.global::<Clock>().get_unfold(), 1.0), "panel not unfolded");
            check(near(ui.global::<Clock>().get_chart(), 1.0), "charts not replayed to the end");
            let (ax, ay) = anchor.get();
            let scale = ui.window().scale_factor();
            let mut x = ax - (380.0 * scale).round() as i32;
            if let Some((left, _, _, _)) = crate::window::work_area_at(ax - 1, ay) {
                x = x.max(left);
            }
            let got = ui.window().position();
            note(format!("main window at {got:?}, expected ({x}, {ay})"));
            check(got == PhysicalPosition::new(x, ay), "main window not at the pill");
            check(!saved().collapsed, "expanded not saved");
            frames("expand", 40);
            snap("6-expanded", ui.window());
            leave(ui.window());
        })
        // 7. Collapse again, then exit; `resume` checks the pill's place.
        .then(300, || {
            begin(7, "Persistence (before exit)");
            double_click(ui().window(), EMPTY);
        })
        .then(900, || {
            let p = pill_window();
            check(pill::folded(), "not collapsed");
            let at = p.window().position();
            note(format!("pill window at {at:?}; exiting"));
            let _ = std::fs::write(dir().join("expected-pill.txt"), format!("{} {}", at.x, at.y));
            snap("7-before-exit", p.window());
            frames("collapse", 20);
            finish();
        });
    s.play();
}

fn resume() {
    let s = Script::new()
        .then(1500, || {
            begin(7, "Persistence (after restart)");
            let p = pill_window();
            let want = std::fs::read_to_string(dir().join("expected-pill.txt")).unwrap_or_default();
            let at = p.window().position();
            note(format!("pill window at {at:?}, saved before exit: {want}"));
            check(pill::folded(), "not collapsed at start");
            check(p.window().is_visible(), "pill not shown");
            check(!ui().window().is_visible(), "main window shown");
            check(want.trim() == format!("{} {}", at.x, at.y), "pill not where it was");
            snap("7-after-restart", p.window());
        })
        // 8. Reduce motion: everything jumps to its end, no animation runs.
        .then(300, || {
            begin(8, "Reduce motion");
            motion::record::set_reduce(Some(true));
            let _ = motion::record::take();
            click(pill_window().window(), PILL);
        })
        .then(60, || {
            let ui = ui();
            let c = ui.global::<Clock>();
            check(ui.window().is_visible() && !pill::folded(), "not expanded");
            check(!pill_window().window().is_visible(), "pill still shown");
            check(near(c.get_unfold(), 1.0) && near(c.get_unfade(), 1.0), "panel not open at once");
            check(near(c.get_chart(), 1.0), "charts animate");
            snap("8-expand-instant", ui.window());
        })
        .then(300, || click(ui().window(), MOON))
        .then(60, || {
            let ui = ui();
            let c = ui.global::<Clock>();
            check(ui.global::<Theme>().get_dark(), "theme not switched");
            check(near(c.get_theme(), 1.0) && near(c.get_icon(), 1.0), "theme fades");
            snap("8-theme-instant", ui.window());
        })
        .then(300, || click(ui().window(), MORE))
        .then(60, || {
            let ui = ui();
            let c = ui.global::<Clock>();
            check(ui.get_menu_open(), "menu not open");
            check(near(c.get_menu_fade(), 1.0) && near(c.get_menu_grow(), 1.0), "menu animates");
            snap("8-menu-instant", ui.window());
            click(ui.window(), OUTSIDE_MENU);
        })
        .then(60, || {
            let ui = ui();
            check(!ui.get_menu_open(), "menu still open");
            check(near(ui.global::<Clock>().get_menu_fade(), 0.0), "menu fades out");
            leave(ui.window());
        })
        .then(300, || double_click(ui().window(), EMPTY))
        .then(60, || {
            let p = pill_window();
            check(pill::folded() && !ui().window().is_visible(), "main window not hidden at once");
            check(p.window().is_visible(), "pill not shown");
            let c = p.global::<Clock>();
            check(near(c.get_pill_grow(), 1.0) && near(c.get_pill_fade(), 1.0), "pill animates");
            snap("8-collapse-instant", p.window());
        })
        .then(200, || {
            let (gaps, animated) = motion::record::take();
            note(format!(
                "{animated} animations started, {} frames ticked (hover clock only)",
                gaps.len()
            ));
            check(animated == 0, "animations ran under reduce motion");
            motion::record::set_reduce(None);
            finish();
        });
    s.play();
}

/// Theme switch every 500 ms for 20 s: the 320 ms colour fade and the
/// 420 ms icon run nearly all the time.
fn cpu() {
    let mut s = Script::new().then(1500, || {
        begin(9, "CPU while animating");
        hover(ui().window(), MOON);
        let _ = motion::record::take();
    });
    for _ in 0..40 {
        s = s.then(500, || click(ui().window(), MOON));
    }
    s.then(600, || {
        let (gaps, _) = motion::record::take();
        let ms: Vec<f64> = gaps.iter().map(|d| d.as_secs_f64() * 1000.0).collect();
        let n = ms.len().max(1);
        let avg = ms.iter().sum::<f64>() / n as f64;
        let max = ms.iter().cloned().fold(0.0, f64::max);
        let slow = ms.iter().filter(|&&m| m > 20.0).count();
        note(format!(
            "40 theme switches: {} frames, avg {avg:.1} ms, max {max:.1} ms, {slow} over 20 ms",
            ms.len()
        ));
        check(slow == 0, format!("{slow} frames over 20 ms"));
        finish();
    })
    .play();
}

// --- Real files, watcher, bridge, countdown ------------------------------

use crate::LimitData;
use chrono::{DateTime, Local, TimeZone, Utc};
use claude_usage::collector::limits::{self, LimitsFile, WindowFile};

/// Folder of a `realtime` or `live` run.
fn files_dir(mode: Mode) -> PathBuf {
    dir().join(if mode == Mode::Live { "live" } else { "realtime" })
}

fn history_file() -> PathBuf {
    files_dir(Mode::Realtime)
        .join("claude")
        .join("projects")
        .join("p1")
        .join("s1.jsonl")
}

/// A fresh app folder; for `realtime` also a made-up Claude folder with a
/// short history and a `limits.json`, as the bridge leaves it.
fn prepare_files(mode: Mode) -> Option<()> {
    let base = files_dir(mode);
    let _ = std::fs::remove_dir_all(&base);
    let app = base.join("appdir");
    std::fs::create_dir_all(&app).ok()?;
    let s = Settings {
        launch_at_startup: false,
        ..Default::default()
    };
    s.save(&app.join(settings::FILE_NAME)).ok()?;
    std::env::set_var("CLAUDE_USAGE_DIR", &app);
    if mode == Mode::Live {
        // The real Claude folder, only read.
        return Some(());
    }
    std::env::set_var("CLAUDE_CONFIG_DIR", base.join("claude"));
    let now = Utc::now();
    let mut text = usage_line("h1", "claude-opus-5-5", 120_000, now - chrono::Duration::hours(26));
    text += &usage_line("h2", "claude-opus-5-5", 80_000, now - chrono::Duration::hours(2));
    append_file(&history_file(), &text);
    let t = now.timestamp();
    let file = LimitsFile {
        five_hour: Some(WindowFile {
            used_percentage: 40.0,
            resets_at: t + 2 * 3600,
        }),
        seven_day: Some(WindowFile {
            used_percentage: 45.0,
            resets_at: t + 3 * 86_400,
        }),
        updated_at: t - 60,
    };
    let bytes = serde_json::to_vec_pretty(&file).ok()?;
    claude_usage::write_atomic(&app.join(limits::FILE_NAME), &bytes).ok()
}

/// One assistant line with usage only (no conversation content).
fn usage_line(uuid: &str, model: &str, tokens: u64, ts: DateTime<Utc>) -> String {
    let ts = ts.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    format!(
        r#"{{"type":"assistant","uuid":"selftest-{uuid}","timestamp":"{ts}","sessionId":"selftest","message":{{"model":"{model}","usage":{{"input_tokens":10,"output_tokens":{},"cache_read_input_tokens":{},"cache_creation_input_tokens":0}}}}}}"#,
        tokens / 10,
        tokens - 10 - tokens / 10
    ) + "\n"
}

fn append_file(path: &Path, text: &str) {
    use std::io::Write as _;
    let ok = (|| -> std::io::Result<()> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        f.write_all(text.as_bytes())
    })();
    check(ok.is_ok(), format!("could not write {}", path.display()));
}

/// Unix seconds `n` seconds from now.
fn from_now(n: i64) -> i64 {
    Utc::now().timestamp() + n
}

fn local(secs: i64) -> DateTime<Local> {
    Local.timestamp_opt(secs, 0).single().unwrap_or_else(Local::now)
}

fn hm(t: DateTime<Local>) -> String {
    t.format("%-I:%M %p").to_string()
}

fn session() -> LimitData {
    ui().get_session()
}

fn week() -> LimitData {
    ui().get_week()
}

fn names() -> Vec<String> {
    let m = ui().get_models();
    (0..m.row_count())
        .filter_map(|i| m.row_data(i))
        .map(|r| r.name.to_string())
        .collect()
}

fn has_model(name: &str) -> bool {
    names().iter().any(|n| n == name)
}

fn total() -> String {
    ui().get_stats().total.to_string()
}

fn probe() -> app::Probe {
    app::with_app(|a| a.probe.clone()).unwrap_or_default()
}

fn alert() -> (i32, String) {
    let ui = ui();
    (ui.get_alert_level(), ui.get_alert_text().to_string())
}

/// `limits.json` as it is now in the test's app folder.
fn limits_file() -> Option<limits::Limits> {
    limits::load(&files_dir(Mode::Realtime).join("appdir").join(limits::FILE_NAME))
}

thread_local! {
    /// When the change under test was written.
    static WRITTEN: Cell<Option<Instant>> = const { Cell::new(None) };
    /// Every write-to-window time of the run, for the summary.
    static LATENCIES: RefCell<Vec<(String, Duration)>> = const { RefCell::new(Vec::new()) };
    /// A number to compare with later (reset time, wake count, …).
    static SAVED: Cell<i64> = const { Cell::new(0) };
    static SAVED_TOTAL: RefCell<String> = const { RefCell::new(String::new()) };
    static SAVED_PROBE: RefCell<app::Probe> = RefCell::new(app::Probe::default());
    /// The second half of a line written in two goes.
    static REST: RefCell<String> = const { RefCell::new(String::new()) };
}

fn mark() {
    WRITTEN.with(|w| w.set(Some(Instant::now())));
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// After an `until`: the change showed, within a second of its write.
fn shown(label: &str, waited: Option<Duration>) {
    if waited.is_none() {
        check(false, format!("{label}: not shown in time"));
        return;
    }
    let took = WRITTEN
        .with(|w| w.get())
        .zip(probe().last_apply)
        .and_then(|(w, a)| a.checked_duration_since(w));
    match took {
        Some(d) => {
            note(format!("{label}: in the window {:.0} ms after the write", ms(d)));
            check(d < Duration::from_secs(1), format!("{label}: {:.0} ms (limit 1 s)", ms(d)));
            LATENCIES.with(|l| l.borrow_mut().push((label.to_string(), d)));
        }
        None => check(false, format!("{label}: no change recorded")),
    }
}

/// Runs `claude-usage-bridge.exe` as Claude Code does: the status line
/// JSON on stdin. Each window: (used %, resets_at Unix seconds).
fn bridge(five: (f64, i64), seven: (f64, i64)) {
    use std::io::Write as _;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let json = format!(
        r#"{{"session_id":"selftest","model":{{"id":"claude-opus-5-5","display_name":"Opus 5.5"}},"rate_limits":{{"five_hour":{{"used_percentage":{},"resets_at":{}}},"seven_day":{{"used_percentage":{},"resets_at":{}}}}}}}"#,
        five.0, five.1, seven.0, seven.1
    );
    let exe = std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name("claude-usage-bridge.exe"))
        .filter(|p| p.exists());
    let Some(exe) = exe else {
        check(false, "claude-usage-bridge.exe not next to the widget (build all bins)");
        return;
    };
    mark();
    let start = Instant::now();
    let run = (|| -> std::io::Result<std::process::Output> {
        let mut child = Command::new(exe)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        child.stdin.take().unwrap().write_all(json.as_bytes())?;
        child.wait_with_output()
    })();
    match run {
        Ok(out) => note(format!(
            "bridge ran {:.0} ms, printed \"{}\"",
            ms(start.elapsed()),
            String::from_utf8_lossy(&out.stdout)
        )),
        Err(e) => check(false, format!("bridge: {e}")),
    }
}

fn realtime() {
    let s = Script::new()
        // 10. Start: history and limits read from the files.
        .until(10_000, || !ui().get_loading(), |t| {
            begin(10, "Start on the files");
            check(t.is_some(), "history not loaded");
            note(format!("history loaded after {:.0} ms", t.map_or(0.0, ms)));
        })
        .then(1500, || {
            let ui = ui();
            note(format!("models {:?}, total {}", names(), total()));
            check(names() == ["Opus 5.5"], "models are not the history's");
            check(
                session().pct == 40 && session().sub.starts_with("Resets in 2h"),
                format!("session {}% \"{}\"", session().pct, session().sub),
            );
            check(
                week().pct == 45 && week().sub == "Resets in 3d",
                format!("week {}% \"{}\"", week().pct, week().sub),
            );
            let want = limits_file().map(|l| hm(l.updated_at)).unwrap_or_default();
            note(format!("footer \"{}\"", ui.get_last_updated()));
            check(ui.get_last_updated() == want.as_str(), format!("footer, expected {want}"));
            check(alert().0 == 0, "an info line shows");
            snap("10-start", ui.window());
        })
        // 11. Lines appended to the history.
        .then(300, || {
            begin(11, "New lines in the history");
            SAVED_TOTAL.with(|t| *t.borrow_mut() = total());
            let now = Utc::now();
            SAVED.with(|s| s.set(now.timestamp()));
            let text = usage_line("n1", "claude-sonnet-5", 400_000, now)
                + &usage_line("n2", "claude-sonnet-5", 400_000, now);
            mark();
            append_file(&history_file(), &text);
        })
        .until(2000, || has_model("Sonnet 5"), |t| {
            shown("two new lines", t);
            let before = SAVED_TOTAL.with(|t| t.borrow().clone());
            note(format!("models {:?}, total {} -> {}", names(), before, total()));
            check(total() != before, "total tokens unchanged");
            let c = ui().global::<Clock>().get_chart();
            check(near(c, 1.0) && !motion::running(), "new data replayed the charts");
            let line = hm(local(SAVED.with(|s| s.get())));
            check(ui().get_last_updated() == line.as_str(), format!("footer not the new line's time {line}"));
            snap("11-new-lines", ui().window());
        })
        // 12. Half a line (still being written) waits for its end.
        .then(300, || {
            begin(12, "Half-written line");
            SAVED_TOTAL.with(|t| *t.borrow_mut() = total());
            SAVED_PROBE.with(|p| *p.borrow_mut() = probe());
            let full = usage_line("p1", "claude-opus-5-5", 50_000, Utc::now());
            let half = full.len() / 2;
            append_file(&history_file(), &full[..half]);
            REST.with(|r| *r.borrow_mut() = full[half..].to_string());
        })
        .then(700, || {
            let before = SAVED_TOTAL.with(|t| t.borrow().clone());
            let updates = SAVED_PROBE.with(|p| p.borrow().updates);
            check(total() == before && probe().updates == updates, "half a line was read");
            note("700 ms after half a line: nothing changed".into());
            mark();
            append_file(&history_file(), &REST.with(|r| r.borrow().clone()));
        })
        .until(2000, || total() != SAVED_TOTAL.with(|t| t.borrow().clone()), |t| {
            shown("rest of the line", t);
        })
        // 13. A new session file in a new folder (recursive watch).
        .then(300, || {
            begin(13, "New file in a new folder");
            let file = files_dir(Mode::Realtime)
                .join("claude")
                .join("projects")
                .join("p2")
                .join("deep")
                .join("s2.jsonl");
            mark();
            append_file(&file, &usage_line("f1", "claude-haiku-5-5", 30_000, Utc::now()));
        })
        .until(2000, || has_model("Haiku 5.5"), |t| {
            shown("new file", t);
            note(format!("models {:?}", names()));
            snap("13-new-file", ui().window());
        })
        // 14. limits.json from the real bridge exe.
        .then(300, || {
            begin(14, "Limits from the bridge");
            bridge((80.0, from_now(3 * 3600)), (50.0, from_now(4 * 86_400)));
        })
        .until(2000, || session().pct == 80, |t| {
            shown("bridge to window", t);
            let (level, text) = alert();
            note(format!("alert {level} \"{text}\", footer \"{}\"", ui().get_last_updated()));
            check(
                level == 1 && text == "Session usage is getting high · 20% left",
                "yellow warning missing",
            );
            check(week().pct == 50, "week not 50%");
            let want = limits_file().map(|l| hm(l.updated_at)).unwrap_or_default();
            check(ui().get_last_updated() == want.as_str(), format!("footer, expected {want}"));
            snap("14-limits", ui().window());
        })
        // 15. The countdown: "2m" turns "1m" when a whole minute is left.
        .then(300, || {
            begin(15, "Countdown");
            let t = from_now(62);
            SAVED.with(|s| s.set(t));
            bridge((30.0, t), (50.0, from_now(4 * 86_400)));
        })
        .until(2000, || session().sub == "Resets in 2m", |t| {
            check(t.is_some(), format!("\"{}\" instead of 2m", session().sub));
            SAVED_PROBE.with(|p| *p.borrow_mut() = probe());
            note("\"Resets in 2m\" shown".into());
        })
        .until(5000, || session().sub == "Resets in 1m", |t| {
            check(t.is_some(), "never turned \"Resets in 1m\"");
            let due = local(SAVED.with(|s| s.get()) - 60);
            let late = (Local::now() - due).num_milliseconds();
            note(format!("\"Resets in 1m\" {late} ms after a minute was left"));
            check((-5..150).contains(&late), format!("countdown {late} ms off"));
            let wakes = probe().wakes - SAVED_PROBE.with(|p| p.borrow().wakes);
            note(format!("timer woke {wakes} time(s) for it"));
            check(wakes == 1, "timer woke more than once: polling?");
            snap("15-countdown-1m", ui().window());
        })
        // 16. Session reset: "Not started yet", green line for 8 s.
        .then(300, || {
            begin(16, "Session reset");
            let t = from_now(3);
            SAVED.with(|s| s.set(t));
            bridge((30.0, t), (45.0, from_now(11 * 3600 + 44 * 60 - 20)));
        })
        .until(2000, || session().pct == 30, |_| {})
        .until(6000, || session().sub == claude_usage::view::NOT_STARTED, |t| {
            check(t.is_some(), "session never reset");
            let late = (Local::now() - local(SAVED.with(|s| s.get()))).num_milliseconds();
            note(format!("\"Not started yet\" {late} ms after resets_at"));
            check((-5..150).contains(&late), format!("reset shown {late} ms off"));
            check(session().pct == 0, "session not 0%");
            let (level, text) = alert();
            note(format!("info line {level} \"{text}\"; week \"{}\"", week().sub));
            check(level == 3 && text == "Session limit has reset", "green line missing");
            check(week().sub == "Resets in 11h 44m", "week countdown");
            SAVED.with(|s| s.set(Local::now().timestamp_millis()));
            snap("16-session-reset", ui().window());
        })
        .until(12_000, || alert().0 == 0, |t| {
            check(t.is_some(), "green line never went away");
            let shown_ms = Local::now().timestamp_millis() - SAVED.with(|s| s.get());
            note(format!("green line shown for {shown_ms} ms"));
            check((7_800..8_300).contains(&shown_ms), "not about 8 s");
            snap("16-line-gone", ui().window());
        })
        // 17. Weekly reset, then Claude Code brings the new week.
        .then(300, || {
            begin(17, "Weekly reset");
            bridge((25.0, from_now(2 * 3600 + 15 * 60 - 20)), (60.0, from_now(2)));
        })
        .until(2000, || week().pct == 60, |_| {})
        .until(5000, || week().sub == claude_usage::view::NOT_STARTED, |t| {
            check(t.is_some(), "week never reset");
            let (level, text) = alert();
            check(level == 3 && text == "Weekly limit has reset", format!("info line {level} \"{text}\""));
        })
        .then(1000, || {
            // The next response: a new week, nothing used yet.
            bridge((25.0, from_now(2 * 3600 + 15 * 60 - 20)), (0.0, from_now(7 * 86_400)));
        })
        .until(2000, || week().sub == "Resets in 7d", |t| {
            shown("new week", t);
            let (level, text) = alert();
            note(format!(
                "session {}% \"{}\", week {}% \"{}\", info {level} \"{text}\"",
                session().pct,
                session().sub,
                week().pct,
                week().sub
            ));
            check(level == 3 && text == "Weekly limit has reset", "green line lost or doubled");
            check(session().sub == "Resets in 2h 15m", "session countdown");
            snap("17-weekly-reset", ui().window());
        })
        .until(12_000, || alert().0 == 0, |t| check(t.is_some(), "green line stays"))
        // 18. A reset while a warning shows: the warning stays, no green.
        .then(300, || {
            begin(18, "Reset under a warning");
            bridge((30.0, from_now(2)), (95.0, from_now(4 * 86_400)));
        })
        .until(2000, || week().pct == 95, |_| {})
        .until(5000, || session().sub == claude_usage::view::NOT_STARTED, |t| {
            check(t.is_some(), "session never reset");
            let (level, text) = alert();
            note(format!("info line {level} \"{text}\""));
            check(
                level == 2 && text == "Weekly limit almost reached · 5% left",
                "the warning should stay, without the green line",
            );
            snap("18-reset-under-warning", ui().window());
        })
        // 19. Collapsed: the pill gets new data too.
        .then(300, || {
            begin(19, "Pill gets new data");
            double_click(ui().window(), EMPTY);
        })
        .then(900, || {
            check(pill::folded(), "not collapsed");
            bridge((55.0, from_now(3600)), (40.0, from_now(4 * 86_400)));
        })
        .until(2000, || pill_window().get_session().pct == 55, |t| {
            shown("bridge to pill", t);
            check(pill_window().get_week().pct == 40, "pill week not 40%");
            snap("19-pill", pill_window().window());
        })
        // 20. Idle: no updates, no polling, no animation.
        .then(9000, || {
            begin(20, "Idle with the watcher on");
            SAVED_PROBE.with(|p| *p.borrow_mut() = probe());
        })
        .then(5000, || {
            let (a, b) = (SAVED_PROBE.with(|p| p.borrow().clone()), probe());
            let wakes = b.wakes - a.wakes;
            note(format!("5 s idle: {} updates, {wakes} timer wakes", b.updates - a.updates));
            check(b.updates == a.updates, "updates while idle");
            check(wakes <= 1, "timer wakes more than once a minute");
            check(!motion::running(), "frame timer on while idle");
            let all = LATENCIES.with(|l| l.borrow().clone());
            let max = all.iter().map(|(_, d)| ms(*d)).fold(0.0, f64::max);
            let avg = all.iter().map(|(_, d)| ms(*d)).sum::<f64>() / all.len().max(1) as f64;
            note(format!(
                "all {} changes of steps 11-19: write to window avg {avg:.0} ms, max {max:.0} ms",
                all.len()
            ));
            finish();
        });
    s.play();
}

/// Watches the real history (read only) while Claude Code is used.
fn live() {
    let secs: u64 = std::env::var("SELFTEST_LIVE_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    Script::new()
        .until(120_000, || !ui().get_loading(), |t| {
            begin(21, "Real Claude Code history (read only)");
            check(t.is_some(), "history not loaded");
            note(format!("history loaded after {:.0} ms", t.map_or(0.0, ms)));
        })
        .then(secs * 1000, move || {
            let p = probe();
            let ms: Vec<f64> = p.latencies.iter().map(|d| ms(*d)).collect();
            let max = ms.iter().cloned().fold(0.0, f64::max);
            let avg = ms.iter().sum::<f64>() / ms.len().max(1) as f64;
            note(format!(
                "{secs} s: {} batches of new lines; file write to window avg {avg:.0} ms, max {max:.0} ms",
                ms.len()
            ));
            note(format!("each (ms): {:?}", ms.iter().map(|m| m.round() as i64).collect::<Vec<_>>()));
            check(!ms.is_empty(), "no new lines: use Claude Code while it runs");
            check(max < 1000.0, "a batch took 1 s or more");
            finish();
        })
        .play();
}
