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
//!
//! Choices are saved in `target/selftest/appdir` (`CLAUDE_USAGE_DIR`); the
//! Run entry in the registry is never touched. The data is the "Main"
//! demo's (`--demo main`).

use crate::{motion, pill, AppWindow, Clock, PillWindow, Tab, Theme};
use claude_usage::settings::{self, Settings, ThemeMode};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, PhysicalPosition, Timer};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Steps,
    Resume,
    Cpu,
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
        _ => return None,
    };
    let app = dir().join("appdir");
    std::env::set_var("CLAUDE_USAGE_DIR", &app);
    if mode == Mode::Steps {
        let _ = std::fs::remove_dir_all(dir());
    }
    if mode != Mode::Resume {
        let _ = std::fs::remove_dir_all(&app);
        std::fs::create_dir_all(&app).ok()?;
        let mut s = Settings::default();
        s.launch_at_startup = false;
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

/// Actions, each after a wait in milliseconds, on the UI thread.
struct Script(VecDeque<(u64, Action)>);

impl Script {
    fn new() -> Self {
        Script(VecDeque::new())
    }

    fn then(mut self, wait_ms: u64, f: impl FnOnce() + 'static) -> Self {
        self.0.push_back((wait_ms, Box::new(f)));
        self
    }

    fn play(mut self) {
        let Some((wait, f)) = self.0.pop_front() else {
            return;
        };
        Timer::single_shot(Duration::from_millis(wait), move || {
            f();
            self.play();
        });
    }
}

/// Runs the chosen mode once the event loop starts.
pub fn start() {
    match mode() {
        Mode::Steps => steps(),
        Mode::Resume => resume(),
        Mode::Cpu => cpu(),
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
