//! `--selftest [steps|resume|cpu]`: the manual test,
//! run by the app on itself. Cargo feature `selftest`; not in
//! normal builds.
//!
//! Each step drives the widget through the same handlers as a real user:
//! pointer events go to the widget's own windows with
//! `Window::dispatch_event` (Slint's input path, not OS input; no other
//! window gets any). Only the cursor's place and the button's state during a
//! drag (`drag::FAKE_POINTER`) are stood in for. Each step saves PNGs of the widget's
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
//! - `setup` (steps 22–28): first run on a made-up Claude folder
//!   in `target/selftest/setup`: the Connect screen, Connect (backup,
//!   chaining of an old status line, Run entry), the real bridge run the
//!   way Claude Code runs the status line (cmd.exe and Git Bash),
//!   Disconnect, Skip, and a second start of the exe from the Run entry's
//!   command (single instance).
//! - `boot` (step 29), run after `setup`: a start as after
//!   signing in to Windows: no Connect screen, the data and the limits show,
//!   the Run entry's path is written again.
//!
//! - `polish` (steps 30-36): the widget stays on the
//!   screen, the menu, the Connect screen, Not connected, the models' share,
//!   the collapse/expand frames and "Last updated".
//! - `hover` (steps 40-47): details under the pointer in the
//!   models' chart and the heatmap. The cards are found in the window's own
//!   pixels, so their place is what was really drawn. Step 46: the chart's
//!   card level with the hovered point in Standard and Spacious, light and
//!   dark; step 47: beside the guide, never over it, 6 px inside the Models
//!   card, every day, size, view, theme and range.
//! - `latency` (steps 49-51): from the input to the first frame of collapse
//!   and expand; `latency-pill`: the same, started as the pill.
//!
//! - `look` (steps 59-67, 93-94): the pictures in tests/look, menu pages,
//!   widget sizes, banners, lock, the corner collapse and expand turn about
//!   and the screen's edges, scale.
//! - `tank` (steps 68-72): the water, its waves and their CPU time.
//! - `save` (steps 73-78): the choices are written once nothing animates,
//!   at most 5 s late, and at once at Close to tray and when Windows ends
//!   the session.
//! - `ranges` (steps 79-82): the Models and Stats ranges apart,
//!   the Activity card in every size and range, the pages of All time, and
//!   the details under the pointer in each view.
//! - `drag` (steps 95-96): the widget's own drag (src/drag.rs) of the
//!   panel and the pill, with a stand-in cursor (`drag::FAKE_POINTER`) and
//!   Slint's pointer events, as a real drag: past each edge of the screen,
//!   Esc, a lost capture, the 4 px threshold, Lock position, a click and a
//!   double-click.
//! - `repaint` (steps 97-98): what moving the pointer over the Models chart
//!   leaves on the screen in partial frames, against a whole frame, in
//!   Standard and Spacious, light and dark (src/selftest/repaint.rs). Runs
//!   offscreen on its own platform; no real window opens.
//! - `tray` (steps 83-92): no taskbar button and not in Alt+Tab,
//!   the tray's click and "Show widget", a second start, and `--quit`,
//!   `--disconnect`, `--forget-startup` on a second widget in its own
//!   folders.
//!
//! The Run entry is written only under `HKCU\Software\ClaudeUsageSelftest`
//! (`CLAUDE_USAGE_RUN_KEY`), which every run deletes at its start and end.
//! `setup` and `boot` also check that the real `~/.claude/settings.json`,
//! the real app `settings.json` and the real Run entry did not change.
//!
//! Choices are saved in `target/selftest/appdir` (`CLAUDE_USAGE_DIR`); the
//! real Run entry in the registry is never touched. The data is the "Main"
//! demo's (`--demo main`), except for `realtime` and `live`, whose app
//! folders are `target/selftest/{realtime,live}/appdir`.

mod anchor;
mod banners;
mod dragging;
mod latency;
mod look;
mod ranges;
pub mod repaint;
mod save;
mod tank;
mod tray_only;

use crate::{app, motion, pill, place, prefs, AppWindow, Clock, PillWindow, Tab, Theme};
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
    Setup,
    Boot,
    Polish,
    Hover,
    /// From the input to the first frame of collapse and expand.
    Latency,
    /// The same, started as the pill.
    LatencyPill,
    /// Next to the pictures in tests/look.
    Look,
    /// Water and waves.
    Tank,
    /// When the choices are written.
    Save,
    /// The Models and Stats ranges, the Activity card's views.
    Ranges,
    /// Tray only, and the installer's command line modes.
    Tray,
    /// The widget's own drag, at the screen's edges.
    Drag,
    /// What the pointer leaves on the Models chart, in partial frames
    /// (offscreen, on its own platform: src/selftest/repaint.rs).
    Repaint,
}

impl Mode {
    /// Runs on files through the watcher, not on the demo data.
    pub fn real_files(self) -> bool {
        matches!(self, Mode::Realtime | Mode::Live | Mode::Setup | Mode::Boot)
    }
}

// Places in the main window (logical pixels, ui/app.slint layout).
// Standard is 350 px wide: what is on the right is 10 px left
// of where it was at 360.
const MOON: (f32, f32) = (280.0, 36.0);
const MORE: (f32, f32) = (314.0, 36.0);
const USAGE_TAB: (f32, f32) = (98.0, 84.0);
const STATS_TAB: (f32, f32) = (252.0, 84.0);
const RANGE: (f32, f32) = (283.0, 296.0);
const MODEL_ROW: (f32, f32) = (170.0, 463.0);
/// Inside the session card, no control of its own.
const EMPTY: (f32, f32) = (32.0, 200.0);
const OUTSIDE_MENU: (f32, f32) = (40.0, 600.0);
/// Middle of the pill (pill window, ui/pill.slint).
const PILL: (f32, f32) = (115.0, 33.0);
/// How far the stand-in cursor drags the pill (step 6), physical pixels.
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
        Some("setup") => Mode::Setup,
        Some("boot") => Mode::Boot,
        Some("polish") => Mode::Polish,
        Some("hover") => Mode::Hover,
        Some("latency") => Mode::Latency,
        Some("latency-pill") => Mode::LatencyPill,
        Some("look") => Mode::Look,
        Some("tank") => Mode::Tank,
        Some("save") => Mode::Save,
        Some("ranges") => Mode::Ranges,
        Some("tray") => Mode::Tray,
        Some("drag") => Mode::Drag,
        Some("repaint") => Mode::Repaint,
        _ => return None,
    };
    // The Run entry goes to the test key only, empty at the start.
    std::env::set_var(startup::KEY_VAR, startup::TEST_KEY);
    let _ = startup::delete_test_key(startup::TEST_KEY);
    record_real_files();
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
            setup_done: true,
            collapsed: mode == Mode::LatencyPill,
            size: if mode == Mode::Look { settings::WidgetSize::Compact } else { Default::default() },
            ..Default::default()
        };
        let s = if mode == Mode::Polish { polish_settings(s) } else { s };
        s.save(&settings_path()).ok()?;
    }
    // A made-up Claude folder, connected to the bridge.
    let claude = dir().join("claude");
    std::env::set_var("CLAUDE_CONFIG_DIR", &claude);
    write_connected(&claude)?;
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
/// The settings file was written since `prefs::record::take` last ran, and
/// never while an animation ran.
fn written(what: &str) {
    let w = prefs::record::take();
    let busy = w.iter().filter(|(_, animating)| *animating).count();
    note(format!("{what}: settings written {} times, {busy} while animating", w.len()));
    check(!w.is_empty(), format!("{what}: settings not written"));
    check(busy == 0, format!("{what}: settings written while animating"));
}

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
    if let Some(i) = ms.iter().position(|&m| m > 20.0) {
        note(format!("{label}: frame {i} is slow, {:.0} ms after the first", ms[..i].iter().sum::<f64>()));
    }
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
        Mode::Setup => "setup",
        Mode::Boot => "boot",
        Mode::Polish => "polish",
        Mode::Hover => "hover",
        Mode::Latency => "latency",
        Mode::LatencyPill => "latency-pill",
        Mode::Look => "look",
        Mode::Tank => "tank",
        Mode::Save => "save",
        Mode::Ranges => "ranges",
        Mode::Tray => "tray",
        Mode::Drag => "drag",
        Mode::Repaint => "repaint",
    };
    // Never leave a test Run entry behind.
    let _ = startup::delete_test_key(startup::TEST_KEY);
    if startup::key_exists(startup::TEST_KEY) {
        begin(99, "Clean-up");
        check(false, "the test registry key is still there");
    }
    PASSED.with(|p| p.set(write_report(name)));
    crate::exit();
}

/// Writes `report-<name>.md`. `true`: written, and every step passed.
fn write_report(name: &str) -> bool {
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
    all && written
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
        Mode::Setup => setup(),
        Mode::Boot => boot(),
        Mode::Polish => polish(),
        Mode::Hover => hover_details(),
        Mode::Latency | Mode::LatencyPill => latency::run(),
        Mode::Look => look::run(),
        Mode::Tank => tank::run(),
        Mode::Save => save::run(),
        Mode::Ranges => ranges::run(),
        Mode::Tray => tray_only::run(),
        Mode::Drag => dragging::run(),
        // Runs before any real window opens (main.rs), never here.
        Mode::Repaint => {}
    }
}

/// Puts the stand-in cursor (`drag::FAKE_POINTER`) on the point `at`
/// (logical pixels) of `win`, with the left button held or not. Nothing in
/// Windows changes.
fn pointer_on(win: &slint::Window, at: (f32, f32), down: bool) {
    let p = win.position();
    let s = win.scale_factor();
    let screen = (p.x + (at.0 * s).round() as i32, p.y + (at.1 * s).round() as i32);
    crate::drag::FAKE_POINTER.with(|f| f.set(Some((screen, down))));
}

/// Moves the stand-in cursor by `by` physical pixels.
fn pointer_by(by: (i32, i32), down: bool) {
    crate::drag::FAKE_POINTER.with(|f| {
        let (at, _) = f.get().unwrap_or_default();
        f.set(Some(((at.0 + by.0, at.1 + by.1), down)));
    });
}

/// The real cursor again.
fn pointer_off() {
    crate::drag::FAKE_POINTER.with(|f| f.set(None));
}

fn steps() {
    let main_pos = Rc::new(Cell::new(PhysicalPosition::new(0, 0)));
    let pill_before = Rc::new(Cell::new(PhysicalPosition::new(0, 0)));
    let anchor = Rc::new(Cell::new(((0, 0), place::Corner::TOP_RIGHT)));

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
                let _ = prefs::record::take();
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
                frames("collapse", 20);
                snap("5-pill", p.window());
                leave(ui.window());
            }
        })
        // 6. Pill: drag (press, move > 4 px, release), then a click.
        .then(300, {
            let pill_before = pill_before.clone();
            move || {
                // The pill's numbers have ended: the collapse is written now.
                check(saved().collapsed, "collapsed not saved");
                written("collapse");
                begin(6, "Pill drag and click");
                let p = pill_window();
                pill_before.set(p.window().position());
                // The drag's own path (src/drag.rs), with a stand-in cursor.
                let moved = (PILL.0 + 12.0, PILL.1);
                pointer_on(p.window(), PILL, true);
                press(p.window(), PILL);
                pointer_on(p.window(), moved, true);
                hover(p.window(), moved);
                check(crate::drag::active(), "drag not started");
                pointer_by(DRAG_BY, true);
                hover(p.window(), moved);
            }
        })
        .then(100, || {
            let p = pill_window();
            pointer_by((0, 0), false);
            pointer_on(p.window(), (PILL.0 + 12.0, PILL.1), false);
            release(p.window(), (PILL.0 + 12.0, PILL.1));
        })
        .then(300, {
            let pill_before = pill_before.clone();
            let anchor = anchor.clone();
            move || {
                check(!crate::drag::active(), "drag not ended");
                pointer_off();
                let p = pill_window();
                let before = pill_before.get();
                let now = p.window().position();
                check(pill::folded() && p.window().is_visible(), "drag opened the window");
                check(
                    now == PhysicalPosition::new(before.x + DRAG_BY.0, before.y + DRAG_BY.1),
                    "pill not moved",
                );
                let s = saved().pill;
                check(s.is_some_and(|s| s.x == now.x && s.y == now.y), "pill position not saved");
                note(format!("pill window moved from {before:?} to {now:?}"));
                snap("6-pill-dragged", p.window());
                anchor.set(pill::opens_from().unwrap_or_default());
                let _ = motion::record::take();
                let _ = prefs::record::take();
                click(p.window(), PILL);
            }
        })
        .then(190, || {
            snap("6-expand-190ms", ui().window());
            check(saved().collapsed && prefs::unsaved(), "expand written while the panel grows");
        })
        // The charts replay once the panel is open: 380 + 900 ms.
        .then(1300, move || {
            let ui = ui();
            let p = pill_window();
            check(!pill::folded(), "still collapsed");
            check(ui.window().is_visible(), "main window not shown");
            check(!p.window().is_visible(), "pill still shown");
            check(near(ui.global::<Clock>().get_unfold(), 1.0), "panel not unfolded");
            check(near(ui.global::<Clock>().get_chart(), 1.0), "charts not replayed to the end");
            let ((ax, ay), c) = anchor.get();
            let want = place::main_at_pill(&ui, (ax, ay), c);
            let got = ui.window().position();
            note(format!("pill corner ({ax}, {ay}) {}, main window at {got:?}, expected {want:?}", c.name()));
            check(got == want, "main window not at the pill");
            frames("expand", 40);
            snap("6-expanded", ui.window());
            leave(ui.window());
        })
        // 7. Collapse again and exit while it still animates: what waited
        // for its end is written at exit. `resume` checks it.
        .then(300, || {
            // Written once the charts had replayed, not while they did.
            check(!saved().collapsed, "expanded not saved");
            written("expand");
            begin(7, "Persistence (exit right after a change)");
            double_click(ui().window(), EMPTY);
        })
        .then(150, || {
            let p = pill_window();
            check(pill::folded() && p.window().is_visible(), "not collapsing");
            check(motion::running(), "the collapse is over already");
            check(!saved().collapsed && prefs::unsaved(), "collapse written while it animates");
            let at = p.window().position();
            note(format!("pill window at {at:?}; exiting 150 ms into the collapse"));
            let _ = std::fs::write(dir().join("expected-pill.txt"), format!("{} {}", at.x, at.y));
            snap("7-before-exit", p.window());
            finish();
        });
    s.play();
}

fn resume() {
    let s = Script::new()
        .then(1500, || {
            begin(7, "Persistence (after restart)");
            check(saved().collapsed, "the collapse before exit was not saved");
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
use claude_usage::{setup as claude_setup, startup};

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
    if matches!(mode, Mode::Setup | Mode::Boot) {
        return prepare_setup(mode);
    }
    let base = files_dir(mode);
    let _ = std::fs::remove_dir_all(&base);
    let app = base.join("appdir");
    std::fs::create_dir_all(&app).ok()?;
    let s = Settings {
        launch_at_startup: false,
        setup_done: true,
        // Plain banners, and no tip how to collapse.
        playful: false,
        pill: Some(settings::Position { x: 100, y: 100 }),
        ..Default::default()
    };
    s.save(&app.join(settings::FILE_NAME)).ok()?;
    std::env::set_var("CLAUDE_USAGE_DIR", &app);
    if mode == Mode::Live {
        // The real Claude folder, only read.
        return Some(());
    }
    std::env::set_var("CLAUDE_CONFIG_DIR", base.join("claude"));
    write_connected(&base.join("claude"))?;
    let now = Utc::now();
    let mut text = usage_line("h1", "claude-opus-5-5", 120_000, now - chrono::Duration::hours(26));
    text += &usage_line("h2", "claude-opus-5-5", 80_000, now - chrono::Duration::hours(2));
    append_file(&history_file(), &text);
    write_plan("claude_pro");
    // An old day known only as a total: in Stats, not in Models.
    let old = (Local::now() - chrono::Duration::days(20)).date_naive();
    let totals = serde_json::json!({"dailyModelTokens":
        [{"date": old.to_string(), "tokensByModel": {"claude-fable-5-2": 210_000}}]});
    std::fs::write(base.join("claude").join("stats-cache.json"), totals.to_string()).ok()?;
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

/// The made-up Claude Code account file.
fn write_plan(kind: &str) {
    let file = files_dir(Mode::Realtime).join("claude").join(".claude.json");
    let v = serde_json::json!({"oauthAccount": {"organizationType": kind}});
    let ok = claude_usage::write_atomic(&file, v.to_string().as_bytes()).is_ok();
    check(ok, "could not write .claude.json");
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
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            note(format!("bridge ran {:.0} ms, printed \"{text}\"", ms(start.elapsed())));
            // No old status line here.
            check(text == claude_usage::statusline::CONNECTED, "bridge output");
        }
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
            let share = ui.get_models().row_data(0).map(|r| r.share.to_string());
            check(share.as_deref() == Some("100%"), format!("Opus share {share:?}"));
            // The imported 210K count in Stats only.
            let st = ui.get_stats();
            note(format!("Stats: favorite {}, total {}", st.favorite, st.total));
            check(
                st.favorite == "Fable 5.2" && total() == claude_usage::format::compact(410_000),
                "Stats without the imported day",
            );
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
            check(ui.get_plan() == "Pro plan", format!("plan \"{}\"", ui.get_plan()));
            snap("10-start", ui.window());
            write_plan("claude_max");
        })
        .until(1000, || ui().get_plan() == "Max plan", |t| {
            check(t.is_some(), "the plan did not change");
            note(format!("plan changed in the window after {:.0} ms", t.map_or(0.0, ms)));
            write_plan("");
        })
        .until(1000, || ui().get_plan().is_empty(), |t| {
            check(t.is_some(), "the plan did not go");
            snap("10-no-plan", ui().window());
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
                level == 1 && text == "Session usage is getting high, 20% left",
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
        .until(12_000, || alert().0 != 3, |t| {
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
                level == 2 && text == "Weekly limit almost reached, 5% left",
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
            check(!ui().get_plan().is_empty(), "no plan in the footer");
            note(format!("footer plan: {}", ui().get_plan()));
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

// --- Setup and startup ---------------------------------------------------

/// The made-up Claude Code settings of `setup`: a status line of its own
/// (to be chained), in Claude Code's own format.
const CLAUDE_SETTINGS: &str = "{\n  \"cleanupPeriodDays\": 3650,\n  \"model\": \"opus\",\n  \"statusLine\": {\n    \"type\": \"command\",\n    \"command\": \"echo OLD-STATUS\",\n    \"padding\": 0\n  },\n  \"theme\": \"dark-ansi\"\n}\n";

/// An app `settings.json` from an older version (no `setup_done`), left
/// collapsed: the Connect screen must still show in the main window.
const OLD_APP_SETTINGS: &str = "{\n  \"theme\": \"light\",\n  \"launch_at_startup\": true,\n  \"collapsed\": true\n}\n";

/// The real files and Run entry, read (never written) at the start.
#[derive(Clone, PartialEq, Debug, Default)]
struct RealFiles {
    claude_settings: Option<Vec<u8>>,
    app_settings: Option<Vec<u8>>,
    run_entry: Option<String>,
}

thread_local! {
    static REAL: RefCell<RealFiles> = RefCell::new(RealFiles::default());
    static STARTED: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn read_real() -> RealFiles {
    let home = dirs::home_dir().unwrap_or_default();
    let local = dirs::data_local_dir().unwrap_or_default();
    RealFiles {
        claude_settings: std::fs::read(home.join(".claude").join("settings.json")).ok(),
        app_settings: std::fs::read(local.join("ClaudeUsage").join(settings::FILE_NAME)).ok(),
        run_entry: startup::RunEntry {
            key: startup::RUN_KEY.into(),
            value: startup::VALUE_NAME.into(),
        }
        .current(),
    }
}

fn record_real_files() {
    STARTED.with(|s| s.set(Some(Instant::now())));
    REAL.with(|r| *r.borrow_mut() = read_real());
}

/// The real files and Run entry are as they were at the start.
fn check_real_untouched() {
    let (before, now) = (REAL.with(|r| r.borrow().clone()), read_real());
    check(before.claude_settings == now.claude_settings, "the real ~/.claude/settings.json changed");
    check(before.app_settings == now.app_settings, "the real app settings.json changed");
    check(before.run_entry == now.run_entry, "the real Run entry changed");
    note(format!(
        "real files unchanged: ~/.claude/settings.json ({} bytes), app settings.json ({} bytes), Run entry {}",
        now.claude_settings.map_or(0, |b| b.len()),
        now.app_settings.map_or(0, |b| b.len()),
        if now.run_entry.is_some() { "present" } else { "absent" }
    ));
}

fn setup_base() -> PathBuf {
    dir().join("setup")
}

fn claude_file() -> PathBuf {
    if mode() == Mode::Polish {
        return dir().join("claude").join("settings.json");
    }
    setup_base().join("claude").join("settings.json")
}

fn setup_app_dir() -> PathBuf {
    setup_base().join("appdir")
}

fn app_settings() -> Settings {
    Settings::load(&setup_app_dir().join(settings::FILE_NAME)).unwrap_or_default()
}

fn backups() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(setup_app_dir().join(claude_setup::BACKUP_DIR))
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    v.sort();
    v
}

fn test_entry() -> startup::RunEntry {
    startup::RunEntry::from_env()
}

fn this_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

fn bridge_path() -> PathBuf {
    claude_setup::bridge_next_to(&this_exe())
}

/// `setup`: fresh folders. `boot`: the folders `setup` left.
fn prepare_setup(mode: Mode) -> Option<()> {
    let base = setup_base();
    let app = setup_app_dir();
    if mode == Mode::Setup {
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&app).ok()?;
        std::fs::write(app.join(settings::FILE_NAME), OLD_APP_SETTINGS).ok()?;
        let claude = base.join("claude");
        std::fs::create_dir_all(&claude).ok()?;
        std::fs::write(claude.join("settings.json"), CLAUDE_SETTINGS).ok()?;
        let now = Utc::now();
        let text = usage_line("b1", "claude-opus-5-5", 90_000, now - chrono::Duration::hours(3));
        let file = claude.join("projects").join("p1").join("s1.jsonl");
        std::fs::create_dir_all(file.parent()?).ok()?;
        std::fs::write(file, text).ok()?;
    } else if !app.join(settings::FILE_NAME).exists() {
        eprintln!("Run --selftest setup first.");
        return None;
    }
    std::env::set_var("CLAUDE_USAGE_DIR", &app);
    std::env::set_var("CLAUDE_CONFIG_DIR", base.join("claude"));
    Some(())
}

/// Main window height, logical pixels.
fn height() -> f32 {
    let ui = ui();
    let w = ui.window();
    w.size().height as f32 / w.scale_factor()
}

// The Connect screen's last row (ui/connect.slint), from the bottom edge.
fn row_y() -> f32 {
    height() - 20.0 - 18.0
}
fn connect_button() -> (f32, f32) {
    (350.0 - 20.0 - 44.0, row_y())
}
fn skip_button() -> (f32, f32) {
    (350.0 - 20.0 - 89.0 - 8.0 - 30.0, row_y())
}
/// Connect in the "Limits not connected" line, above the footer.
fn banner_connect() -> (f32, f32) {
    (287.0, height() - 83.0)
}
fn startup_box() -> (f32, f32) {
    (20.0 + 8.0, row_y())
}
// ⋮ menu items (tests/look/menu-open.png, and models-hidden-menu.png).
const MENU_MODELS: (f32, f32) = (226.0, 167.0);
const MENU_SETTINGS: (f32, f32) = (226.0, 339.0);
const MENU_TRAY: (f32, f32) = (226.0, 371.0);
/// On the Settings page (menu-settings.png).
const MENU_STARTUP: (f32, f32) = (226.0, 144.0);
const MENU_CONNECT: (f32, f32) = (226.0, 266.0);
const COMPACT_MODELS: (f32, f32) = (226.0, 131.0);

fn open_menu() {
    click(ui().window(), MORE);
}

/// The status line JSON of Claude Code with these limits (session and week
/// in %, both resetting later).
fn status_json(session: f64, week: f64) -> String {
    format!(
        r#"{{"session_id":"selftest","model":{{"id":"claude-opus-5-5","display_name":"Opus 5.5"}},"rate_limits":{{"five_hour":{{"used_percentage":{session},"resets_at":{}}},"seven_day":{{"used_percentage":{week},"resets_at":{}}}}}}}"#,
        from_now(2 * 3600),
        from_now(3 * 86_400)
    )
}

/// The shells Claude Code may run the status line in: cmd.exe, Git Bash,
/// Windows PowerShell. Session/week sent through each: 33/52, 34/53, 35/54.
fn shells() -> [(&'static str, PathBuf); 3] {
    let sys = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default().join("System32");
    let git = std::env::var_os("ProgramFiles").map(PathBuf::from).unwrap_or_default();
    [
        ("cmd.exe", sys.join("cmd.exe")),
        ("Git Bash", git.join("Git").join("bin").join("bash.exe")),
        ("PowerShell", sys.join("WindowsPowerShell").join("v1.0").join("powershell.exe")),
    ]
}

/// Runs the status line in shell `i` and checks its output.
fn status_line_in(i: usize) {
    let (name, path) = shells()[i].clone();
    let (s, w) = (33.0 + i as f64, 52.0 + i as f64);
    if !path.exists() {
        check(false, format!("{name} not found at {}", path.display()));
        return;
    }
    match run_status_line(&path, &status_line_command(), &status_json(s, w)) {
        Some((out, took)) => {
            note(format!("{name}: \"{}\" in {:.0} ms", out.trim_end(), ms(took)));
            // The old line's output and nothing else.
            check(out.trim_end() == "OLD-STATUS", format!("{name} output {out:?}"));
        }
        None => check(false, format!("could not run the status line in {name}")),
    }
}

fn shown_in(i: usize, t: Option<Duration>) {
    shown(&format!("{} status line to window", shells()[i].0), t);
    check(week().pct == 52 + i as i32, format!("week not {}%", 52 + i));
}

/// Runs the configured `statusLine.command` the way Claude Code (Node)
/// would in that shell: the command as one argument, quoted as Node quotes
/// it, the JSON on stdin. Returns stdout and the time taken.
fn run_status_line(shell: &Path, command: &str, json: &str) -> Option<(String, Duration)> {
    use claude_usage::statusline::{quote_arg, Shell};
    use std::io::Write as _;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let name = shell.file_name().unwrap_or_default().to_string_lossy().to_string();
    let mut c = Command::new(shell);
    match Shell::from_exe_name(&name) {
        Shell::Bash => c.arg("-c").raw_arg(quote_arg(command)),
        Shell::PowerShell => c.args(["-NoProfile", "-Command"]).raw_arg(quote_arg(command)),
        Shell::Cmd => c.raw_arg(format!("/d /s /c \"{command}\"")),
    };
    mark();
    let start = Instant::now();
    let mut child = c
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .ok()?;
    child.stdin.take()?.write_all(json.as_bytes()).ok()?;
    let out = child.wait_with_output().ok()?;
    Some((String::from_utf8_lossy(&out.stdout).to_string(), start.elapsed()))
}

fn status_line_command() -> String {
    std::fs::read_to_string(claude_file())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v["statusLine"]["command"].as_str().map(String::from))
        .unwrap_or_default()
}

fn original_line() -> serde_json::Value {
    serde_json::from_str::<serde_json::Value>(CLAUDE_SETTINGS).unwrap()["statusLine"].clone()
}

/// The file after Connect: only `statusLine.command` differs, key order kept.
fn check_connected_file() {
    let text = std::fs::read_to_string(claude_file()).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let keys: Vec<String> = v.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
    check(keys == ["cleanupPeriodDays", "model", "statusLine", "theme"], format!("key order {keys:?}"));
    let want = claude_setup::bridge_command(&bridge_path());
    check(v["statusLine"]["command"] == want.as_str(), format!("statusLine.command {}", v["statusLine"]["command"]));
    check(v["statusLine"]["type"] == "command" && v["statusLine"]["padding"] == 0, "statusLine type/padding changed");
    let expected = CLAUDE_SETTINGS.replace(
        "\"echo OLD-STATUS\"",
        &serde_json::to_string(&want).unwrap_or_default(),
    );
    check(text == expected, "the file differs elsewhere than statusLine.command");
    note(format!("statusLine.command = {want}"));
}

fn setup() {
    let s = Script::new()
        // 22. First run: the Connect screen.
        .then(1500, || {
            begin(22, "First run: Connect screen");
            let ui = ui();
            check(ui.get_setup(), "no Connect screen");
            check(ui.window().is_visible(), "main window not shown");
            check(!pill::folded(), "started collapsed (settings said so, setup must win)");
            check(!ui.get_connected(), "menu says connected");
            check(test_entry().current().is_none(), "Run entry written before the setup");
            check(
                std::fs::read_to_string(claude_file()).ok().as_deref() == Some(CLAUDE_SETTINGS),
                "Claude settings changed before Connect",
            );
            check(!app_settings().setup_done, "setup_done already set");
            note(format!("window {:.0} px high", height()));
            snap("22-connect-light", ui.window());
            // No ⋮ here: the theme button sits where ⋮ would be.
            click(ui.window(), MORE);
        })
        .then(800, || {
            check(ui().global::<Theme>().get_dark(), "theme button did not switch to dark");
            snap("22-connect-dark", ui().window());
            click(ui().window(), MORE);
        })
        .then(800, || check(!ui().global::<Theme>().get_dark(), "theme not back to light"))
        // 23. Connect.
        .then(800, || {
            begin(23, "Connect");
            click(ui().window(), connect_button());
        })
        .then(400, || {
            let ui = ui();
            check(!ui.get_setup(), "still on the Connect screen");
            check(ui.get_setup_error().is_empty(), format!("error: {}", ui.get_setup_error()));
            check(ui.get_connected(), "menu does not say Disconnect");
            check_connected_file();
            let b = backups();
            check(b.len() == 1, format!("{} backups", b.len()));
            if let Some(f) = b.first() {
                check(
                    std::fs::read_to_string(f).ok().as_deref() == Some(CLAUDE_SETTINGS),
                    "backup differs from the file before Connect",
                );
                note(format!("backup {}", f.file_name().unwrap_or_default().to_string_lossy()));
            }
            let s = app_settings();
            check(s.setup_done, "setup_done not saved");
            check(s.previous_status_line == Some(original_line()), "old status line not stored");
            check(s.launch_at_startup && !s.collapsed, "launch/collapsed not saved");
            let want = startup::command(&this_exe());
            let got = test_entry().current();
            check(got.as_deref() == Some(want.as_str()), format!("test Run entry {got:?}"));
            note(format!("test Run entry (HKCU\\{}\\{}) = {want}", startup::TEST_KEY, startup::VALUE_NAME));
            check(ui.get_tab() == Tab::Usage, "not on the Usage tab");
            snap("23-connected", ui.window());
        })
        // 24. Claude Code runs the status line: cmd.exe, then Git Bash.
        .then(300, || {
            begin(24, "Status line: bridge + chained old line, three shells");
            status_line_in(0);
        })
        .until(2000, || session().pct == 33, |t| shown_in(0, t))
        .then(200, || status_line_in(1))
        .until(2000, || session().pct == 34, |t| shown_in(1, t))
        .then(200, || status_line_in(2))
        .until(2000, || session().pct == 35, |t| {
            shown_in(2, t);
            snap("24-limits", ui().window());
        })
        // 25. Disconnect from the menu.
        .then(300, || {
            begin(25, "Disconnect from the menu");
            click(ui().window(), MORE);
        })
        .then(400, || {
            click(ui().window(), MENU_SETTINGS);
        })
        .then(200, || {
            snap("25-menu-disconnect", ui().window());
            click(ui().window(), MENU_CONNECT);
        })
        .then(500, || {
            check(!ui().get_connected(), "menu still says Disconnect");
            check(
                std::fs::read_to_string(claude_file()).ok().as_deref() == Some(CLAUDE_SETTINGS),
                "file not back to the original, byte for byte",
            );
            check(backups().len() == 2, format!("{} backups", backups().len()));
            check(app_settings().previous_status_line.is_none(), "old line still stored");
            check(test_entry().current().is_some(), "Disconnect removed the Run entry");
            note("settings.json back to the original, byte for byte".into());
        })
        // 26. Skip with the box off, as on a first run, then Connect from
        // the line under the models.
        .then(300, || {
            begin(26, "Skip on the Connect screen, then Connect from the banner");
            let ui = ui();
            check(session().off && alert().0 == 4, "not shown as not connected");
            ui.set_setup(true);
        })
        .then(500, || {
            let ui = ui();
            check(ui.get_setup_startup(), "box not checked (launch is on)");
            click(ui.window(), startup_box());
        })
        .then(300, || {
            check(!ui().get_setup_startup(), "box did not uncheck");
            snap("26-box-off", ui().window());
            click(ui().window(), skip_button());
        })
        .then(500, || {
            let ui = ui();
            check(!ui.get_setup(), "Skip did not close the screen");
            check(
                std::fs::read_to_string(claude_file()).ok().as_deref() == Some(CLAUDE_SETTINGS),
                "Skip changed Claude's settings",
            );
            check(test_entry().current().is_none(), "Run entry still there with the box off");
            check(!ui.get_launch_at_startup() && !app_settings().launch_at_startup, "launch still on");
            check(backups().len() == 2, "Skip made a backup");
            check(session().off && alert().0 == 4, "Skip: not shown as not connected");
            snap("26-skipped", ui.window());
            click(ui.window(), banner_connect());
        })
        .then(500, || {
            check(session().pct == 35 && !session().off, "limits not back at once");
            open_menu();
        })
        .then(400, || click(ui().window(), MENU_SETTINGS))
        .then(200, || click(ui().window(), MENU_STARTUP))
        .then(500, || {
            let ui = ui();
            check(!ui.get_setup() && ui.get_connected(), "not connected again");
            check_connected_file();
            check(app_settings().previous_status_line == Some(original_line()), "old line not stored again");
            check(test_entry().current().is_some() && ui.get_launch_at_startup(), "Run entry not back");
            check(backups().len() == 3, format!("{} backups", backups().len()));
            check(!ui.get_menu_open(), "Launch at startup kept the menu open");
        })
        // 27. A second start, from the Run entry's command, while hidden.
        .then(300, || {
            begin(27, "Second start (Run entry's command) shows this widget");
            open_menu();
        })
        .then(400, || click(ui().window(), MENU_TRAY))
        .then(500, || {
            check(!ui().window().is_visible(), "Close to tray did not hide the window");
            let cmd = test_entry().current().unwrap_or_default();
            // `"<exe>" --minimized`, as Windows runs it at sign-in.
            let mut parts = cmd.splitn(3, '"');
            let exe = parts.nth(1).unwrap_or_default().to_string();
            let args: Vec<String> = parts.next().unwrap_or_default().split_whitespace().map(String::from).collect();
            note(format!("started: {cmd}"));
            mark();
            match std::process::Command::new(&exe).args(&args).spawn() {
                Ok(child) => SECOND.with(|s| *s.borrow_mut() = Some(child)),
                Err(e) => check(false, format!("could not start {exe}: {e}")),
            }
        })
        .until(5000, || ui().window().is_visible(), |t| {
            match t {
                Some(d) => note(format!("window shown {:.0} ms after the second start", ms(d))),
                None => check(false, "the running widget did not show"),
            }
        })
        .until(5000, second_exited, |t| {
            let code = SECOND.with(|s| s.borrow_mut().as_mut().and_then(|c| c.try_wait().ok().flatten()));
            match (t, code) {
                (Some(d), Some(c)) => {
                    note(format!("second process had ended {:.0} ms after the window showed, exit code {:?}", ms(d), c.code()));
                    check(c.success(), "second process failed");
                }
                _ => {
                    SECOND.with(|s| {
                        if let Some(c) = s.borrow_mut().as_mut() {
                            let _ = c.kill();
                        }
                    });
                    check(false, "second process still running (killed)");
                }
            }
            snap("27-shown", ui().window());
        })
        // 28. Nothing real was touched; the test key goes.
        .then(300, || {
            begin(28, "Real files untouched, test key removed");
            check_real_untouched();
            check(startup::delete_test_key(startup::TEST_KEY).is_ok(), "could not delete the test key");
            check(!startup::key_exists(startup::TEST_KEY), "test key still there");
            note(format!("HKCU\\{} deleted", startup::TEST_KEY));
            finish();
        });
    s.play();
}

thread_local! {
    static SECOND: RefCell<Option<std::process::Child>> = const { RefCell::new(None) };
}

fn second_exited() -> bool {
    SECOND.with(|s| {
        s.borrow_mut()
            .as_mut()
            .is_none_or(|c| matches!(c.try_wait(), Ok(Some(_))))
    })
}

/// A start as after signing in, on the folders `setup` left.
fn boot() {
    Script::new()
        .until(10_000, || !ui().get_loading(), |t| {
            begin(29, "Start after sign-in");
            check(t.is_some(), "history not loaded");
            let since = STARTED.with(|s| s.get()).map(|s| s.elapsed());
            note(format!(
                "history loaded {:.0} ms after the process started",
                since.map_or(0.0, ms)
            ));
        })
        .then(300, || {
            let ui = ui();
            check(!ui.get_setup(), "Connect screen again");
            check(ui.window().is_visible() && !pill::folded(), "window not shown");
            check(ui.get_connected(), "not connected");
            check(session().pct == 35 && week().pct == 54, format!("limits {}% / {}%", session().pct, week().pct));
            check(has_model("Opus 5.5"), "history not shown");
            let want = startup::command(&this_exe());
            check(test_entry().current().as_deref() == Some(want.as_str()), "Run entry not written again");
            note(format!("limits {}% / {}%, models {:?}, footer \"{}\"", session().pct, week().pct, names(), ui.get_last_updated()));
            snap("29-boot", ui.window());
            check_real_untouched();
            finish();
        })
        .play();
}

// --- Fixes ---------------------------------------------------------------

/// Claude Code settings whose status line is this build's bridge.
fn write_connected(claude: &Path) -> Option<()> {
    let v = serde_json::json!({
        "model": "opus",
        "statusLine": {"type": "command", "command": claude_setup::bridge_command(&bridge_path())}
    });
    std::fs::create_dir_all(claude).ok()?;
    std::fs::write(claude.join("settings.json"), serde_json::to_vec_pretty(&v).ok()?).ok()
}

/// The widget was left half off the screen's bottom-right corner.
fn polish_settings(s: Settings) -> Settings {
    let (right, bottom) = crate::window::work_area_at(0, 0).map_or((1920, 1080), |a| (a.2, a.3));
    Settings {
        window: Some(settings::Position { x: right - 200, y: bottom - 300 }),
        ..s
    }
}

/// The shown window (the pill without its shadow): left, top, right, bottom.
fn shown_rect() -> (i32, i32, i32, i32) {
    if pill::folded() {
        return pill::rect().unwrap_or_default();
    }
    let (p, s) = (ui().window().position(), ui().window().size());
    (p.x, p.y, p.x + s.width as i32, p.y + s.height as i32)
}

fn check_inside(what: &str) {
    let r = shown_rect();
    let a = crate::window::work_area_of((r.0, r.1), (r.2 - r.0, r.3 - r.1)).unwrap_or_default();
    note(format!("{what}: {r:?} in {a:?}"));
    check(
        r.0 >= a.0 && r.1 >= a.1 && r.2 <= a.2 && r.3 <= a.3,
        format!("{what}: outside the screen"),
    );
}

/// Puts the shown window where a drag could leave it.
fn put(x: i32, y: i32) {
    let at = PhysicalPosition::new(x, y);
    if pill::folded() {
        pill_window().window().set_position(at);
    } else {
        ui().window().set_position(at);
    }
}

/// Places partly outside each corner of the first screen.
fn corners() -> [(&'static str, (i32, i32)); 4] {
    let a = crate::window::work_area_at(0, 0).unwrap_or_default();
    [
        ("top left", (a.0 - 60, a.1 - 30)),
        ("top right", (a.2 - 100, a.1 - 30)),
        ("bottom right", (a.2 - 100, a.3 - 40)),
        ("bottom left", (a.0 - 60, a.3 - 40)),
    ]
}

/// What the desktop shows now: the panel and the pill at their places, over
/// grey (each drawn by Slint). `at`: the panel's corner on the screen.
fn desktop(at: PhysicalPosition, size: (u32, u32)) -> Vec<u8> {
    let mut rgb = [0xE9u8, 0xE9, 0xEC].repeat((size.0 * size.1) as usize);
    for win in [ui().window(), pill_window().window()] {
        if !win.is_visible() {
            continue;
        }
        let Ok(b) = win.take_snapshot() else { continue };
        let p = win.position();
        let margin = 24;
        for (i, px) in b.as_slice().iter().enumerate() {
            let x = i as i32 % b.width() as i32 + p.x - at.x + margin;
            let y = i as i32 / b.width() as i32 + p.y - at.y + margin;
            if x < 0 || y < 0 || x >= size.0 as i32 || y >= size.1 as i32 {
                continue;
            }
            let o = ((y as u32 * size.0 + x as u32) * 3) as usize;
            for (d, c) in rgb[o..o + 3].iter_mut().zip([px.r, px.g, px.b]) {
                let a = px.a as u32;
                *d = ((c as u32 * a + *d as u32 * (255 - a) + 127) / 255) as u8;
            }
        }
    }
    rgb
}

/// Frames at exact times of the running animation, side by side.
fn strip(name: &str, start: i64, times: &[i64], at: PhysicalPosition) {
    let s = ui().window().size();
    let size = (s.width + 48, s.height + 48);
    let frames: Vec<Vec<u8>> = times
        .iter()
        .map(|t| {
            motion::set_fake_now(start + t);
            motion::tick();
            let c = ui().global::<Clock>().get_unfold();
            let (pc, pf) = {
                let p = pill_window();
                let c = p.global::<Clock>();
                (c.get_pill_grow(), c.get_pill_fade())
            };
            note(format!(
                "{t} ms: panel scale {:.2}, opacity {:.2}; pill scale {:.2}, opacity {pf:.2}",
                0.3 + 0.7 * c,
                ui().global::<Clock>().get_unfade(),
                0.6 + 0.4 * pc,
            ));
            desktop(at, size)
        })
        .collect();
    let (w, n) = (size.0 as usize * 3, frames.len());
    let mut rgb = Vec::with_capacity(w * n * size.1 as usize);
    for y in 0..size.1 as usize {
        for f in &frames {
            rgb.extend_from_slice(&f[y * w..(y + 1) * w]);
        }
    }
    let file = format!("{name}.png");
    let saved = (|| -> Result<(), Box<dyn std::error::Error>> {
        let out = std::io::BufWriter::new(std::fs::File::create(dir().join(&file))?);
        let mut enc = png::Encoder::new(out, size.0 * n as u32, size.1);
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

/// The widget's clock at `time` today, `days` from today.
fn set_clock(days: i64, time: (u32, u32, u32)) {
    let now = Local::now();
    let day = now.date_naive() + chrono::Duration::days(days);
    let at = day
        .and_hms_opt(time.0, time.1, time.2)
        .and_then(|t| Local.from_local_datetime(&t).earliest())
        .unwrap_or(now);
    app::CLOCK_OFFSET.with(|o| o.set(at - now));
    app::with_app(app::App::wake);
}

fn footer() -> String {
    ui().get_last_updated().to_string()
}

fn polish() {
    let start = Rc::new(Cell::new((0i64, PhysicalPosition::new(0, 0))));
    let mut s = Script::new()
        // 30. Always on the screen.
        .then(1500, || {
            begin(30, "Panel and pill stay on the screen");
            check_inside("start, saved half off the screen");
        });
    for (name, (x, y)) in corners() {
        s = s
            .then(100, move || {
                put(x, y);
                place::dropped(|| {});
            })
            .then(400, move || check_inside(&format!("panel dropped {name}")));
    }
    // Height changes at the bottom edge: models hidden, then shown.
    s = s
        .then(100, || click(ui().window(), MORE))
        .then(400, || click(ui().window(), MENU_MODELS))
        .then(500, || {
            check(!ui().get_show_models(), "models not hidden");
            let a = crate::window::work_area_at(0, 0).unwrap_or_default();
            put(300, a.3 - ui().window().size().height as i32);
        })
        .then(200, || {
            check_inside("short panel at the bottom");
            click(ui().window(), MORE);
        })
        // 31. The menu of the short panel.
        .then(400, || {
            let bottom = 56.0 + 282.0;
            note(format!("short panel {:.0} px high, menu ends at {bottom}", height()));
            check(height() >= bottom, "menu runs past the window");
            snap("31-menu-compact", ui().window());
            click(ui().window(), COMPACT_MODELS);
        })
        .then(500, || {
            check(ui().get_show_models(), "models not shown again");
            check_inside("panel grown at the bottom");
            // Another monitor setup: Windows tells every top-level window.
            let a = crate::window::work_area_at(0, 0).unwrap_or_default();
            put(a.2 - 50, a.3 - 100);
            screen_message();
        })
        .then(600, || {
            check_inside("after a display change");
            double_click(ui().window(), EMPTY);
        })
        .then(900, || check(pill::folded(), "not collapsed"));
    for (name, (x, y)) in corners() {
        s = s
            .then(100, move || {
                put(x, y);
                place::dropped(pill::save_pill_position);
            })
            .then(400, move || {
                check_inside(&format!("pill dropped {name}"));
                pill::expand(&ui());
            })
            .then(1500, move || {
                check(!pill::folded() && ui().window().is_visible(), "not expanded");
                check(!ui().get_folding(), "panel still drawn as a picture");
                check_inside(&format!("opened from the pill {name}"));
                pill::collapse(&ui());
            })
            .then(900, || {});
    }
    s.then(100, || {
            let a = crate::window::work_area_at(0, 0).unwrap_or_default();
            put(a.2 - 50, a.3 - 20);
            screen_message();
        })
        .then(600, || {
            check_inside("pill after a display change");
            pill::expand(&ui());
        })
        .then(1500, || {
            let _ = motion::record::take();
            begin(31, "Menu");
            let a = crate::window::work_area_at(0, 0).unwrap_or_default();
            put(a.2 - 560, a.1 + 20);
            click(ui().window(), MORE);
        })
        .then(400, || {
            check(height() >= 56.0 + 370.0, "menu runs past the window");
            snap("31-menu-open", ui().window());
            ui().global::<Theme>().invoke_toggle();
        })
        .then(500, || {
            snap("31-menu-dark", ui().window());
            ui().global::<Theme>().invoke_toggle();
            click(ui().window(), OUTSIDE_MENU);
        })
        // The shortest panel: bar view, no models, no line under them.
        .then(500, || {
            ui().set_show_models(false);
            ui().set_bar_view(true);
            ui().set_alert_level(0);
            click(ui().window(), MORE);
        })
        .then(400, || {
            note(format!("shortest panel {:.0} px, menu ends at 338", height()));
            check(height() >= 338.0, "menu runs past the shortest window");
            snap("31-menu-compact-bar", ui().window());
            click(ui().window(), (20.0, 300.0));
            ui().set_bar_view(false);
            ui().set_show_models(true);
            app::with_app(app::App::wake);
        })
        // 32. Connect screen.
        .then(500, || {
            begin(32, "Connect screen");
            ui().set_setup(true);
        })
        .then(500, || {
            let (h, want) = (height(), ui().get_content_height());
            note(format!("window {h:.0} px, content {want:.0} px (design 536)"));
            check((h - want).abs() < 1.0, "window is not as high as its content");
            snap("32-connect-light", ui().window());
            ui().global::<Theme>().invoke_toggle();
        })
        .then(500, || {
            snap("32-connect-dark", ui().window());
            ui().global::<Theme>().invoke_toggle();
            ui().set_setup(false);
        })
        // 33. Disconnect, Connect from the line, from the menu.
        .then(500, || {
            begin(33, "Disconnect and Connect");
            check(session().pct == 10 && !session().off, "limits not shown before");
            click(ui().window(), MORE);
        })
        .then(400, || click(ui().window(), MENU_SETTINGS))
        .then(200, || click(ui().window(), MENU_CONNECT))
        .then(1200, || {
            let ui = ui();
            check(!ui.get_connected(), "still connected");
            check(status_line_command().is_empty(), "bridge still in settings.json");
            check(session().off && week().off, "old limits still shown");
            check(session().sub == "Not connected", format!("\"{}\"", session().sub));
            check(alert() == (4, "Limits not connected".into()), format!("{:?}", alert()));
            check(pill_window().get_session().off, "pill still has numbers");
            snap("33-not-connected", ui.window());
            ui.set_bar_view(true);
        })
        .then(300, || {
            snap("33-not-connected-bar", ui().window());
            ui().set_bar_view(false);
            ui().global::<Theme>().invoke_toggle();
        })
        .then(500, || {
            snap("33-not-connected-dark", ui().window());
            ui().global::<Theme>().invoke_toggle();
            click(ui().window(), MORE);
        })
        .then(500, || {
            snap("33-not-connected-menu", ui().window());
            click(ui().window(), OUTSIDE_MENU);
        })
        .then(300, || pill::collapse(&ui()))
        .then(900, || {
            snap("33-not-connected-pill", pill_window().window());
            pill::expand(&ui());
        })
        .then(1500, || click(ui().window(), banner_connect()))
        .then(1200, || {
            let ui = ui();
            check(ui.get_connected() && !ui.get_setup(), "banner did not connect");
            check(!status_line_command().is_empty(), "bridge not in settings.json");
            check(session().pct == 10 && week().pct == 98 && alert().0 == 2, "limits not back");
            snap("33-reconnected", ui.window());
        })
        // 34. Share of each model.
        .then(100, || {
            begin(34, "Models' share");
            let m = ui().get_models();
            for r in (0..m.row_count()).filter_map(|i| m.row_data(i)) {
                note(format!("{}: {} ({})", r.name, r.share, r.detail));
                check(r.share != "100%" && r.share != "0%", "share rounded away");
            }
        })
        // 35. Collapse and expand at exact times.
        .then(300, {
            let start = start.clone();
            move || {
                begin(35, "Collapse and expand frames");
                start.set((motion::freeze(), ui().window().position()));
                double_click(ui().window(), EMPTY);
            }
        })
        .then(60, {
            let start = start.clone();
            move || {
                let (t, at) = start.get();
                strip("35-collapse-frames", t, &[0, 100, 190, 280, 380, 460], at);
                check(!ui().window().is_visible(), "main window not hidden at the end");
                motion::unfreeze();
            }
        })
        .then(900, {
            let start = start.clone();
            move || {
                let at = start.get().1;
                start.set((motion::freeze(), at));
                click(pill_window().window(), PILL);
            }
        })
        .then(150, {
            let start = start.clone();
            move || {
                let (t, at) = start.get();
                // At 380 ms the charts start over.
                strip("35-expand-frames", t, &[0, 100, 190, 280, 379], at);
                motion::tick();
                motion::unfreeze();
            }
        })
        .then(1800, || {
            check(near(ui().global::<Clock>().get_chart(), 1.0), "charts did not replay to the end");
            check(!pill_window().window().is_visible(), "pill still shown");
            let _ = motion::record::take();
            double_click(ui().window(), EMPTY);
        })
        .then(900, || {
            frames("collapse, real time", 20);
            click(pill_window().window(), PILL);
        })
        .then(1800, || frames("expand, real time", 40))
        // 36. Last updated. The demo's limits are from 1:48 PM today.
        .then(100, || {
            begin(36, "Last updated");
            for (days, time, want) in [
                (0, (14, 0, 0), "1:48 PM".to_string()),
                (1, (0, 5, 0), "yesterday, 1:48 PM".into()),
                (2, (9, 0, 0), "2 days ago, 1:48 PM".into()),
                (6, (9, 0, 0), "6 days ago, 1:48 PM".into()),
            ] {
                set_clock(days, time);
                note(format!("+{days} days: \"Last updated {}\"", footer()));
                check(footer() == want, format!("expected {want}"));
                snap(&format!("36-plus-{days}-days"), ui().window());
            }
            let day = Local::now().date_naive();
            set_clock(7, (9, 0, 0));
            let date = claude_usage::format::short_date(day);
            use chrono::Datelike;
            let same_year = (day + chrono::Duration::days(7)).year() == day.year();
            let want = if same_year { format!("{date}, 1:48 PM") } else { format!("{date}, {}", day.year()) };
            check(footer() == want, format!("+7 days: {}", footer()));
            note(format!("+7 days: \"Last updated {}\"", footer()));
            set_clock(366, (9, 0, 0));
            check(footer() == format!("{date}, {}", day.year()), format!("+366 days: {}", footer()));
            note(format!("+366 days: \"Last updated {}\"", footer()));
            // Two seconds before midnight; nothing else happens.
            set_clock(0, (23, 59, 58));
            check(footer() == "1:48 PM", format!("before midnight: {}", footer()));
        })
        .until(5000, || footer() == "yesterday, 1:48 PM", |t| {
            match t {
                Some(d) => note(format!("23:59:58 -> midnight: changed by itself after {:.0} ms", ms(d))),
                None => check(false, format!("still \"{}\" after midnight", footer())),
            }
            snap("36-after-midnight", ui().window());
            app::CLOCK_OFFSET.with(|o| o.set(chrono::Duration::zero()));
            check_real_untouched();
            finish();
        })
        .play();
}

// --- Details under the pointer -------------------------------------------

/// Top-left corner of the chart and of the heatmap's first day, and the
/// cards they are in (left, top, right, bottom); logical pixels.
const CHART: (f32, f32) = (35.0, 317.0);
const HEAT: (f32, f32) = (63.0, 183.0);
const MODELS_CARD: (f32, f32, f32, f32) = (20.0, 272.0, 330.0, 588.0);
const ACTIVITY_CARD: (f32, f32, f32, f32) = (20.0, 116.0, 330.0, 330.0);
/// Heatmap in Standard: cell 12, a cell and its gap 16.
const HEAT_CELL: f32 = 12.0;
const HEAT_PITCH: f32 = 16.0;

/// The details card drawn inside `area`, found by its background colour:
/// left, top, right, bottom in logical pixels. `None`: no card.
fn details(area: (f32, f32, f32, f32)) -> Option<(f32, f32, f32, f32)> {
    motion::record::skip_next();
    let ui = ui();
    let scale = ui.window().scale_factor();
    let dark = ui.global::<Theme>().get_dark();
    let bg = if dark { [0x28, 0x28, 0x2C] } else { [0xFF, 0xFF, 0xFF] };
    let buf = ui.window().take_snapshot().ok()?;
    let w = buf.width() as usize;
    let px = |v: f32| (v * scale).round() as usize;
    let (x0, y0, x1, y1) = (px(area.0) + 2, px(area.1) + 2, px(area.2) - 2, px(area.3) - 2);
    let hit = |x: usize, y: usize| {
        let p = buf.as_slice()[y * w + x];
        [p.r, p.g, p.b] == bg
    };
    // A card fills long stretches; single pixels of text do not count.
    let cols: Vec<usize> =
        (x0..x1).filter(|&x| (y0..y1).filter(|&y| hit(x, y)).count() > 20).collect();
    let rows: Vec<usize> =
        (y0..y1).filter(|&y| (x0..x1).filter(|&x| hit(x, y)).count() > 20).collect();
    // The 1 px border belongs to the card.
    let lo = |v: usize| v as f32 / scale - 1.0;
    let hi = |v: usize| (v + 1) as f32 / scale + 1.0;
    Some((lo(*cols.first()?), lo(*rows.first()?), hi(*cols.last()?), hi(*rows.last()?)))
}

/// The card in `area` is where it should be, and inside `area`.
fn check_details(what: &str, area: (f32, f32, f32, f32), want: (f32, f32, f32, f32)) {
    let Some(got) = details(area) else {
        check(false, format!("{what}: no card"));
        return;
    };
    let off = [got.0 - want.0, got.1 - want.1, got.2 - want.2, got.3 - want.3];
    let worst = off.iter().fold(0.0f32, |m, d| m.max(d.abs()));
    note(format!(
        "{what}: card x {:.0}-{:.0}, y {:.0}-{:.0} (off by {worst:.1} px at most)",
        got.0, got.2, got.1, got.3
    ));
    check(worst <= 1.6, format!("{what}: expected {want:?}, got {got:?}"));
    check(
        got.0 >= area.0 && got.1 >= area.1 && got.2 <= area.2 && got.3 <= area.3,
        format!("{what}: card leaves its panel"),
    );
}

fn check_no_details(what: &str) {
    let area = if ui().get_tab() == Tab::Usage { MODELS_CARD } else { ACTIVITY_CARD };
    let got = details(area);
    note(format!("{what}: {}", if got.is_none() { "nothing shown" } else { "still shown" }));
    check(got.is_none(), format!("{what}: {got:?}"));
}

/// Points at the chart, `x` (0-1) along the plot and `y` px down.
fn point_chart(x: f32, y: f32) {
    let plot = ui().get_chart().width - 34.0;
    hover(ui().window(), (CHART.0 + 34.0 + plot * x, CHART.1 + y));
}

/// Checks the card for the pointer `x` (0-1) along the plot.
fn check_chart(what: &str, x: f32) {
    let data = ui().get_chart();
    let i = (x * (data.days.row_count() - 1) as f32).round() as usize;
    let Some(day) = data.days.row_data(i) else {
        check(false, "no such day");
        return;
    };
    let lines = data.lines.row_count();
    let values: Vec<String> = (0..lines)
        .rev()
        .filter_map(|l| Some(format!("{} {}", data.lines.row_data(l)?.name, day.points.row_data(l)?.value)))
        .collect();
    let (left, side) = card_side(&data, &day);
    let left = CHART.0 + left;
    let (top, height, _) = card_level(&data, &day);
    let what = format!("{what}: {} ({}), card {side}", day.date, values.join(", "));
    check_details(&what, MODELS_CARD, (left, CHART.1 + top, left + CARD_W, CHART.1 + top + height));
}

/// From the chart's sides to the inside of the Models card's border (15 px
/// padding, less the 1 px border); step 47 finds it in the pixels.
const BORDER_INSIDE: f32 = 14.0;
/// The chart's hover card: 132 px wide, at most 8 px past the chart's
/// sides, so 6 px from the Models card's border at least.
const CARD_W: f32 = 132.0;
const CARD_BOX: f32 = 8.0;
const BORDER_ROOM: f32 = BORDER_INSIDE - CARD_BOX;

/// Where the hover card of `day` goes across,
/// worked out here, within `CARD_BOX` past the chart's sides (6 px
/// inside the Models card's border): 12 px right of the guide where it
/// fits, else 12 px left of it where it fits; where neither fits, against
/// that edge on the side with more room, closer to the guide but 8 px away
/// at least.
/// Its left in the chart, and which side. Also checks the app's `card_left`
/// against it.
fn card_side(data: &crate::ChartData, day: &crate::ChartDayData) -> (f32, &'static str) {
    let (lo, hi) = (-CARD_BOX, data.width + CARD_BOX);
    let (right, left) = (day.x + 12.0, day.x - 12.0 - CARD_W);
    let (at, side) = if right + CARD_W <= hi {
        (right.round(), "on the right")
    } else if left >= lo {
        (left.round(), "on the left")
    } else if hi - day.x >= day.x - lo {
        ((hi - CARD_W).round().max((day.x + 8.0).ceil()), "on the right, closer")
    } else {
        (lo.round().min((day.x - 8.0 - CARD_W).floor()), "on the left, closer")
    };
    check(
        near(day.card_left, at),
        format!("{}: card_left {} instead of {at} (guide at {})", day.date, day.card_left, day.x),
    );
    (at, side)
}

/// The room between the card at `left` and the guide at `x`.
fn card_gap(left: f32, x: f32) -> f32 {
    if left > x { left - x } else { x - (left + CARD_W) }
}

/// Where the hover card of `day` goes up and down,
/// worked out here from the points: its top in the chart,
/// its height, and whether it is level with the highest point, or held at
/// the top or 8 px above the zero line. Also checks the app's `card_top` against it.
fn card_level(data: &crate::ChartData, day: &crate::ChartDayData) -> (f32, f32, &'static str) {
    let ys: Vec<f32> = (0..day.points.row_count()).filter_map(|l| day.points.row_data(l)).map(|p| p.y).collect();
    let height = 34.0 + 19.0 * ys.len() as f32;
    let highest = ys.iter().copied().fold(f32::INFINITY, f32::min);
    // Its middle on the highest point, its bottom 8 px above the zero line
    // at least, its top no higher than 2 px above the chart.
    let middle = highest - height / 2.0;
    let floor = data.height - 6.0 - 8.0 - height;
    let top = middle.min(floor).max(-2.0).round();
    let how = if top <= -2.0 {
        "at the top"
    } else if top >= floor.round() {
        "above the zero line"
    } else {
        "level with the highest point"
    };
    check(
        near(day.card_top, top),
        format!("{}: card_top {} instead of {top} (highest point {highest})", day.date, day.card_top),
    );
    (top, height, how)
}

/// The chart's top-left corner in the window, found by its grid.
fn find_chart() -> Option<(f32, f32)> {
    motion::record::skip_next();
    let ui = ui();
    let scale = ui.window().scale_factor();
    let data = ui.get_chart();
    let buf = ui.window().take_snapshot().ok()?;
    let w = buf.width() as usize;
    let pixel = |x: usize, y: usize| {
        let p = buf.as_slice()[y * w + x];
        [p.r, p.g, p.b]
    };
    let dark = ui.global::<Theme>().get_dark();
    let size = (w, buf.height() as usize);
    let (left, top) = repaint::find_chart(size, pixel, data.width - 34.0, data.height - 12.0, dark, scale)?;
    Some((left as f32 / scale - 34.0, top as f32 / scale - 6.0))
}

/// 46: the card goes up and down with the hovered point, in Standard and
/// Spacious, light and dark, with two sets of three models: a day whose
/// highest point is high (the card at the top), low (8 px above the zero
/// line) and,
/// where the chart is tall enough, between (level with it).
fn card_levels(mut s: Script) -> Script {
    s = s.then(0, || begin(46, "Chart: hover card level with the point"));
    // The chart's place and the days to point at, for the case at hand.
    let found: Rc<RefCell<Option<((f32, f32), Vec<(usize, &'static str)>)>>> = Rc::default();
    for size in [settings::WidgetSize::Standard, settings::WidgetSize::Spacious] {
        for dark in [false, true] {
            for data in ["main", "many"] {
                let case = format!("{} {} {data}", size.label(), if dark { "dark" } else { "light" });
                let (f1, c1) = (found.clone(), case.clone());
                s = s
                    .then(60, move || {
                        leave(ui().window());
                        crate::choose_size(&ui(), size);
                        if ui().global::<Theme>().get_dark() != dark {
                            ui().global::<Theme>().invoke_toggle();
                        }
                        if let Some(d) = crate::demo::parse(data) {
                            app::with_app(|a| a.set_store(d.store));
                        }
                    })
                    // A new size may bring the pointer back: away again.
                    .then(1800, || leave(ui().window()))
                    .then(400, move || *f1.borrow_mut() = card_days(&c1, size));
                for k in 0..3 {
                    let (f2, f3, c2) = (found.clone(), found.clone(), case.clone());
                    s = s
                        .then(60, move || {
                            let Some((origin, days)) = f2.borrow().clone() else { return };
                            let data = ui().get_chart();
                            if let Some(day) = days.get(k).and_then(|d| data.days.row_data(d.0)) {
                                // A pixel inside the plot: the grid finds it within one.
                                let x = day.x.clamp(35.0, data.width - 1.0);
                                hover(ui().window(), (origin.0 + x, origin.1 + data.height / 2.0));
                            }
                        })
                        .then(400, move || {
                            let Some((origin, days)) = f3.borrow().clone() else { return };
                            if let Some(&(i, how)) = days.get(k) {
                                check_card_level(&c2, origin, i, how);
                            }
                        });
                }
            }
        }
    }
    s.then(60, || {
        leave(ui().window());
        crate::choose_size(&ui(), settings::WidgetSize::Standard);
        if ui().global::<Theme>().get_dark() {
            ui().global::<Theme>().invoke_toggle();
        }
    })
    .then(1800, || leave(ui().window()))
}

/// 47: the card never covers the guide or its dots and stays 6 px inside
/// the Models card's border: every day of the chart pointed at, in Standard and
/// Spacious, tank and bar, light and dark, each range. The guide, the
/// card's edges and the Models card's border are found in the pixels.
fn beside_the_guide(mut s: Script) -> Script {
    use claude_usage::store::Range;
    s = s.then(0, || begin(47, "Chart: hover card beside the guide, never over it, 6 px inside the Models card"));
    // The chart's place, and the window before the pointer came.
    type Found = Option<((f32, f32), (Vec<[u8; 3]>, usize))>;
    let origin: Rc<RefCell<Found>> = Rc::default();
    for size in [settings::WidgetSize::Standard, settings::WidgetSize::Spacious] {
        for bar in [false, true] {
            for dark in [false, true] {
                for range in [Range::AllTime, Range::Last30Days, Range::Last7Days] {
                    let case = format!(
                        "{} {} {} {}",
                        size.label(),
                        if bar { "bar" } else { "tank" },
                        if dark { "dark" } else { "light" },
                        range.label()
                    );
                    let (o1, o2, c1, c2) = (origin.clone(), origin.clone(), case.clone(), case.clone());
                    s = s
                        .then(60, move || {
                            leave(ui().window());
                            crate::choose_size(&ui(), size);
                            crate::choose_view(&ui(), bar);
                            if ui().global::<Theme>().get_dark() != dark {
                                ui().global::<Theme>().invoke_toggle();
                            }
                            if let Some(d) = crate::demo::parse("main") {
                                app::with_app(|a| a.set_store(d.store));
                            }
                            for _ in 0..3 {
                                if ui().get_range_label() == range.label() {
                                    break;
                                }
                                ui().invoke_cycle_range();
                            }
                        })
                        .then(1800, || leave(ui().window()))
                        .then(400, move || {
                            check(ui().get_range_label() == range.label(), format!("{c1}: range not set"));
                            let found = find_chart();
                            if found.is_none() {
                                check(false, format!("{c1}: the chart's grid was not found"));
                                snap(&format!("47-{}-no-chart", c1.replace(' ', "-")), ui().window());
                            }
                            // The grid finds the plot within a pixel.
                            let found = found.map(|o| {
                                if size == settings::WidgetSize::Standard && !bar {
                                    let off = (o.0 - CHART.0).abs().max((o.1 - CHART.1).abs());
                                    check(off <= 1.5, format!("{c1}: chart at {o:?}, not {CHART:?}"));
                                    CHART
                                } else {
                                    o
                                }
                            });
                            *o1.borrow_mut() = found.zip(pixels());
                            // The card fades in once: let it.
                            if let Some(o) = found {
                                hover(ui().window(), (o.0 + 35.0, o.1 + ui().get_chart().height / 2.0));
                            }
                        })
                        .then(400, move || {
                            if let Some((o, before)) = o2.borrow_mut().take() {
                                check_every_day(&c2, o, before);
                            }
                            leave(ui().window());
                        });
                }
            }
        }
    }
    s.then(60, || {
        leave(ui().window());
        crate::choose_size(&ui(), settings::WidgetSize::Standard);
        crate::choose_view(&ui(), false);
        if ui().global::<Theme>().get_dark() {
            ui().global::<Theme>().invoke_toggle();
        }
        for _ in 0..3 {
            if ui().get_range_label() == claude_usage::store::Range::AllTime.label() {
                break;
            }
            ui().invoke_cycle_range();
        }
    })
    .then(1800, || leave(ui().window()))
}

/// The window's pixels, physical, and its width.
fn pixels() -> Option<(Vec<[u8; 3]>, usize)> {
    motion::record::skip_next();
    let buf = ui().window().take_snapshot().ok()?;
    Some((buf.as_slice().iter().map(|p| [p.r, p.g, p.b]).collect(), buf.width() as usize))
}

/// The inside of the Models card's border, left and right, logical
/// pixels: from the chart at `origin` out along a row between the Y labels,
/// the first pixel that is not the card's own colour, in the window's
/// pixels before the pointer came. A border smoothed over two pixels
/// counts from the first.
fn models_box(origin: (f32, f32), height: f32, width: f32, pixels: &[[u8; 3]], w: usize) -> Option<(f32, f32)> {
    let scale = ui().window().scale_factor();
    let dark = ui().global::<Theme>().get_dark();
    let card = if dark { [0x23, 0x23, 0x26] } else { [0xF7, 0xF7, 0xF5] };
    let px = |v: f32| (v * scale).round() as usize;
    // The labels: 12 px from 0 and from half the drop.
    let row = px(origin.1 + 6.0 + (height - 12.0) / 4.0);
    let at = |c: usize| pixels.get(row * w + c).copied();
    let left = (0..px(origin.0)).rev().find(|&c| at(c) != Some(card))?;
    // The lines' round ends reach 1 px past the chart.
    let right = (px(origin.0 + width + 2.0)..w).find(|&c| at(c) != Some(card))?;
    Some(((left + 1) as f32 / scale, right as f32 / scale))
}

/// Points at every day of the chart at `origin` in turn. In the pixels: the
/// guide is still seen (a column of dashes that were not there before the
/// pointer came), the card's edge by it is 12 px away (8 to 12 where 12
/// fits on neither side), on the side `card_side` says, and its far edge
/// stays 6 px from the Models card's border at least.
fn check_every_day(case: &str, origin: (f32, f32), before: (Vec<[u8; 3]>, usize)) {
    let data = ui().get_chart();
    let scale = ui().window().scale_factor();
    let dark = ui().global::<Theme>().get_dark();
    let bg = if dark { [0x28, 0x28, 0x2C] } else { [0xFF, 0xFF, 0xFF] };
    let (before, w) = before;
    let px = |v: f32| (v * scale).round() as usize;
    // The Models card's inside, measured, against `CARD_BOX`.
    let Some(inside) = models_box(origin, data.height, data.width, &before, w) else {
        check(false, format!("{case}: the Models card's border was not found"));
        return;
    };
    let edges = (inside.0 - origin.0, inside.1 - origin.0 - data.width);
    note(format!(
        "{case}: Models card's inside {:.1}-{:.1}, {:.1} px left and {:.1} px right of the chart",
        inside.0, inside.1, -edges.0, edges.1
    ));
    check(
        (edges.0 + BORDER_INSIDE).abs() <= 1.0 && (edges.1 - BORDER_INSIDE).abs() <= 1.0,
        format!("{case}: the Models card's inside is not {BORDER_INSIDE} px past the chart: {edges:?}"),
    );
    // The guide's dashes run from 4 px to 10 px above the chart's bottom.
    let rows = px(origin.1 + 8.0)..px(origin.1 + data.height - 12.0);
    let (mut least, mut most, mut out, mut bad) = (f32::MAX, f32::MIN, 0, 0);
    // The least room to the border, in the pixels; the days of case 3.
    let mut room = f32::MAX;
    let mut closer: Vec<String> = Vec::new();
    let days = data.days.row_count();
    for i in 0..days {
        let Some(day) = data.days.row_data(i) else { continue };
        // A pixel inside the plot: the grid finds it within one.
        let x = day.x.clamp(35.0, data.width - 1.0);
        hover(ui().window(), (origin.0 + x, origin.1 + data.height / 2.0));
        let (left, side) = card_side(&data, &day);
        let want = card_gap(left, day.x);
        if left < 0.0 || left + CARD_W > data.width {
            out += 1;
        }
        if side.ends_with("closer") {
            closer.push(format!("{} (x {:.1}, {side}, {want:.1} px)", day.date, day.x));
        }
        // Worked out: 6 px inside the Models card, 8 px from the guide at least.
        let (l, r) = (origin.0 + left, origin.0 + left + CARD_W);
        if want < 8.0 || l < inside.0 + BORDER_ROOM - 0.5 || r > inside.1 - BORDER_ROOM + 0.5 {
            bad += 1;
            check(
                false,
                format!("{case}, {}: card {side} at {l}-{r}, {want} px from the guide, inside is {inside:?}", day.date),
            );
        }
        let Some((after, _)) = pixels() else { continue };
        let changed = |c: usize, y: usize| {
            let (a, b) = (after[y * w + c], before[y * w + c]);
            (0..3).any(|k| (a[k] as i32 - b[k] as i32).abs() > 20)
        };
        // The column nearest where the guide should be that changed most.
        let near = px(origin.0 + day.x);
        let guide = (near.saturating_sub(px(4.0))..=near + px(4.0))
            .map(|c| (rows.clone().filter(|&y| changed(c, y)).count(), c))
            .max();
        let Some((_, guide)) = guide.filter(|g| g.0 >= rows.len() / 3) else {
            bad += 1;
            check(false, format!("{case}, {}: the guide is not seen", day.date));
            snap(&format!("47-{}-{i}", case.replace(' ', "-")), ui().window());
            continue;
        };
        // The card's edge, along its middle row (its round corners are
        // above and below; its text starts 11 px in).
        let (top, height, _) = card_level(&data, &day);
        let row = px(origin.1 + top + height / 2.0);
        let is_bg = |c: usize| after[row * w + c] == bg && after[row * w + c + 1] == bg;
        let reach = px(30.0);
        let border = scale;
        let first = if left > day.x {
            (guide + 1..guide + reach).find(|&c| is_bg(c))
        } else {
            (guide.saturating_sub(reach)..guide).rev().find(|&c| is_bg(c))
        };
        let gap = first.map(|c| {
            if left > day.x {
                (c as f32 - border - (guide as f32 + 0.5)) / scale
            } else {
                (guide as f32 + 0.5 - (c as f32 + 1.0 + border)) / scale
            }
        });
        let (Some(first), Some(gap)) = (first, gap) else {
            bad += 1;
            check(false, format!("{case}, {}: no card {side} within 30 px of the guide", day.date));
            snap(&format!("47-{}-{i}", case.replace(' ', "-")), ui().window());
            continue;
        };
        least = least.min(gap);
        most = most.max(gap);
        // As worked out, within 2: the card's place is rounded to a whole
        // pixel, and at 125 % its edge falls on a fraction of one, smoothed.
        // A card over the guide hides it, or comes 0 px or less from it.
        if (gap - want).abs() > 2.0 {
            bad += 1;
            check(false, format!("{case}, {}: card {side}, {gap:.1} px from the guide, not {want}", day.date));
            if bad == 1 {
                snap(&format!("47-{}-{i}", case.replace(' ', "-")), ui().window());
            }
        }
        // Its far edge: across the clear row under the date (26 px down),
        // the last pixel of its own colour, then its border.
        let clear = px(origin.1 + top + 26.0);
        let own = |c: usize| after.get(clear * w + c) == Some(&bg);
        let far = if left > day.x {
            (first..w).take_while(|&c| own(c)).last().map(|c| (c + 1) as f32 / scale + 1.0)
        } else {
            (0..=first).rev().take_while(|&c| own(c)).last().map(|c| c as f32 / scale - 1.0)
        };
        let Some(far) = far else {
            bad += 1;
            check(false, format!("{case}, {}: the card's far edge is not found", day.date));
            continue;
        };
        // From the Models card's border, in pixels: 6 px at least (a
        // smoothed edge: 1 px).
        let gap_border = if left > day.x { inside.1 - far } else { far - inside.0 };
        room = room.min(gap_border);
        if gap_border < BORDER_ROOM - 1.0 {
            bad += 1;
            check(false, format!("{case}, {}: card {side}, {gap_border:.1} px from the Models card's border", day.date));
            if bad == 1 {
                snap(&format!("47-{}-{i}", case.replace(' ', "-")), ui().window());
            }
        }
    }
    note(format!(
        "{case}: {days} days, the card {least:.1}-{most:.1} px from the guide, out of the chart on {out}, \
         {room:.1} px from the Models card's border at least, closer to the guide (case 3) on {}{}",
        if closer.is_empty() { "none".to_string() } else { closer.join(", ") },
        if bad > 0 { format!(", {bad} wrong") } else { String::new() }
    ));
}

/// The chart's top-left corner and a day of each kind (the first found).
fn card_days(case: &str, size: settings::WidgetSize) -> Option<((f32, f32), Vec<(usize, &'static str)>)> {
    let Some(origin) = find_chart() else {
        check(false, format!("{case}: the chart's grid was not found"));
        snap(&format!("46-{}-no-chart", case.replace(' ', "-")), ui().window());
        return None;
    };
    // The grid finds the plot within a pixel; the place in Standard is known.
    let origin = if size == settings::WidgetSize::Standard {
        let off = (origin.0 - CHART.0).abs().max((origin.1 - CHART.1).abs());
        check(off <= 1.5, format!("{case}: chart at {origin:?}, not {CHART:?}"));
        CHART
    } else {
        origin
    };
    let data = ui().get_chart();
    let mut picked: Vec<(usize, &'static str)> = Vec::new();
    for i in 0..data.days.row_count() {
        let Some(day) = data.days.row_data(i) else { continue };
        // Days whose card stays inside the chart box, where it is found.
        let (left, _) = card_side(&data, &day);
        if left < 0.0 || left + CARD_W > data.width {
            continue;
        }
        let (_, _, how) = card_level(&data, &day);
        if !picked.iter().any(|p| p.1 == how) {
            picked.push((i, how));
        }
    }
    let kinds: Vec<&str> = picked.iter().map(|p| p.1).collect();
    note(format!(
        "{case}: chart at {:.0},{:.0}, {}x{}, days: {}",
        origin.0,
        origin.1,
        data.width,
        data.height,
        kinds.join(", ")
    ));
    if size == settings::WidgetSize::Spacious {
        let all = ["at the top", "level with the highest point", "above the zero line"];
        check(all.iter().all(|k| kinds.contains(k)), format!("{case}: not every kind of day"));
    } else {
        // 96 px high, a card of 91: 8 px above the zero line would put its
        // top above -2, so it stays at the top.
        check(kinds == ["at the top"], format!("{case}: the card not always at the top"));
    }
    Some((origin, picked))
}

/// The card of day `i`, pointed at, is where `card_level` puts it, inside
/// the chart box (2 px above it at most).
fn check_card_level(case: &str, origin: (f32, f32), i: usize, how: &str) {
    let data = ui().get_chart();
    let Some(day) = data.days.row_data(i) else { return };
    let area = (origin.0 - 2.0, origin.1 - 6.0, origin.0 + data.width + 2.0, origin.1 + data.height + 2.0);
    let left = origin.0 + card_side(&data, &day).0;
    let (top, height, _) = card_level(&data, &day);
    let top = origin.1 + top;
    check_details(&format!("{case}, {}: {how}", day.date), area, (left, top, left + CARD_W, top + height));
    snap(&format!("46-{}-{}", case.replace(' ', "-"), how.replace(' ', "-")), ui().window());
}

fn point_day(week: usize, row: usize) {
    let at = |o: f32, i: usize| o + i as f32 * HEAT_PITCH + HEAT_CELL / 2.0;
    hover(ui().window(), (at(HEAT.0, week), at(HEAT.1, row)));
}

fn check_day(what: &str, week: usize, row: usize) {
    let Some(d) = ui().get_heat_cells().row_data(week * 7 + row) else {
        check(false, "no such day");
        return;
    };
    let idle = d.tokens.is_empty();
    // 124 / 136 px wide (the date has no year).
    let (w, h) = match (idle, d.sessions.is_empty()) {
        (true, _) => (124.0, 50.0),
        (_, true) => (136.0, 51.0),
        _ => (136.0, 69.0),
    };
    let right = 15.0 * HEAT_PITCH - (HEAT_PITCH - HEAT_CELL) + 8.0;
    let left = (week as f32 * HEAT_PITCH + HEAT_CELL / 2.0 - w / 2.0).clamp(-26.0, right - w) + HEAT.0;
    let below = HEAT_CELL + 6.0;
    let top = HEAT.1 + row as f32 * HEAT_PITCH + if row < 3 { below } else if idle { -52.0 } else { -h - 3.0 };
    let text = if idle {
        "No activity".to_string()
    } else {
        let sessions = if d.sessions.is_empty() { "row hidden" } else { d.sessions.as_str() };
        format!("Tokens {}, Sessions {sessions}", d.tokens)
    };
    let what = format!("{what}: {} ({text})", d.date);
    check_details(&what, ACTIVITY_CARD, (left, top, left + w, top + h));
}

/// First day of the heatmap from `from` on that fits.
fn find_day(from: usize, ok: impl Fn(&crate::HeatCellData) -> bool) -> (usize, usize) {
    let cells = ui().get_heat_cells();
    let i = (from..cells.row_count()).find(|&i| cells.row_data(i).is_some_and(|d| ok(&d)));
    check(i.is_some(), "no such day in the heatmap");
    let i = i.unwrap_or(0);
    (i / 7, i % 7)
}

/// CPU time this process has used, ms.
fn cpu_ms() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut t = [FILETIME::default(); 4];
    let [a, b, kernel, user] = &mut t;
    let read = unsafe { GetProcessTimes(GetCurrentProcess(), a, b, kernel, user) };
    check(read.is_ok(), "no CPU time");
    let ms = |f: &FILETIME| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e4;
    ms(kernel) + ms(user)
}

/// The next 10 s must use no CPU.
fn idle_cpu(s: Script, what: &'static str) -> Script {
    let start = Rc::new(Cell::new(0.0));
    let from = start.clone();
    s.then(1000, move || from.set(cpu_ms())).then(10_000, move || {
        let used = cpu_ms() - start.get();
        note(format!("{what}: {used:.1} ms CPU in 10 s = {:.2} %", used / 100.0));
        // Windows counts in steps of 15.6 ms.
        check(used < 16.0, format!("{what}: not idle"));
        check(!motion::running(), format!("{what}: frame timer on"));
    })
}

/// Days ago: just before the made-up history begins.
const OLD_DAY: i64 = 64;

fn hover_details() {
    // Nothing here may start an animation.
    let quiet = |what: &'static str| {
        let (gaps, animated) = motion::record::take();
        note(format!("{what}: {animated} animations, {} frames", gaps.len()));
        check(animated == 0 && gaps.is_empty(), format!("{what}: something animated"));
        check(near(ui().global::<Clock>().get_chart(), 1.0), "charts replayed");
    };
    let mut s = Script::new().then(1500, || {
        begin(40, "Chart: details of a day");
        let _ = motion::record::take();
        check_no_details("before");
    });
    for (name, x, y) in [
        ("left edge", 0.0f32, 50.0f32),
        ("peak", 10.0 / 63.0, 50.0),
        ("middle, top edge", 0.40, 0.5),
        // Around the middle of 280 px: from x 136 to 144 the card fits in
        // the chart on neither side, so it leaves it, up to 6 px from the
        // Models card's border, still 12 px from the guide (right up to
        // x 144, then left). Which side each day takes is in the report (`card_side`);
        // step 47 checks every day.
        ("before the middle", 0.37, 50.0),
        ("just before the middle", 0.39, 50.0),
        ("just past the middle", 0.455, 50.0),
        ("past the middle", 0.49, 50.0),
        ("three quarters, bottom edge", 0.75, 95.5),
        ("right edge", 0.999, 50.0),
    ] {
        s = s.then(60, move || point_chart(x, y)).then(60, move || {
            check_chart(name, x);
            snap(&format!("40-chart-{}", name.replace([' ', ','], "-")), ui().window());
        });
    }
    s = s
        .then(60, || hover(ui().window(), EMPTY))
        .then(60, || {
            check_no_details("pointer on another card");
            point_chart(0.5, 50.0);
        })
        .then(60, || {
            check(details(MODELS_CARD).is_some(), "card not back");
            leave(ui().window());
        })
        .then(60, move || {
            check_no_details("pointer out of the window");
            quiet("all moves");
        })
        // 41. Focus, dark, three models with values.
        .then(60, || {
            begin(41, "Chart: focus, dark, many models");
            app::with_app(|a| a.set_focus(Some(0)));
        })
        .then(1200, || point_chart(10.0 / 63.0, 50.0))
        .then(60, || {
            check_chart("focused", 10.0 / 63.0);
            snap("41-chart-focus", ui().window());
            app::with_app(|a| a.set_focus(None));
            ui().global::<Theme>().invoke_toggle();
        })
        .then(1200, || {
            check_chart("dark", 10.0 / 63.0);
            snap("41-chart-dark", ui().window());
            ui().global::<Theme>().invoke_toggle();
            if let Some(d) = crate::demo::parse("many") {
                app::with_app(|a| a.set_store(d.store));
            }
        })
        .then(1200, || point_chart(49.0 / 63.0, 50.0))
        .then(60, || {
            check_chart("three models", 49.0 / 63.0);
            snap("41-chart-many", ui().window());
            begin(42, "Idle with the details shown, and after");
            let _ = motion::record::take();
        });
    // The waves of the new data end first.
    s = s.then(13_000, || check(!crate::wave::running(), "waves do not end"));
    s = idle_cpu(s, "pointer still on the chart");
    s = s.then(0, || {
        check(details(MODELS_CARD).is_some(), "card gone while the pointer is still");
        leave(ui().window());
    });
    s = idle_cpu(s, "pointer gone")
        // 43. Heatmap, with days known only from stats-cache: one with a
        // number of sessions, one without.
        .then(0, || {
            begin(43, "Heatmap: details of a day");
            if let Some(d) = crate::demo::parse("main") {
                let mut store = d.store;
                let day = |ago| (Local::now() - chrono::Duration::days(ago)).date_naive().to_string();
                let tokens = |ago| {
                    serde_json::json!({"date": day(ago), "tokensByModel": {"claude-opus-5-5": 310_000_000}})
                };
                store.import_missing(claude_usage::collector::stats_cache::parse(&serde_json::json!({
                    "dailyModelTokens": [tokens(OLD_DAY), tokens(80)],
                    "dailyActivity": [{"date": day(OLD_DAY), "messageCount": 52, "sessionCount": 3}],
                })));
                app::with_app(|a| a.set_store(store));
            }
            click(ui().window(), STATS_TAB);
        })
        .then(1300, || {
            let _ = motion::record::take();
            check_no_details("before");
        });
    type Pick = fn() -> (usize, usize);
    let days: [(&'static str, Pick); 9] = [
        ("top left corner", || (0, 0)),
        ("bottom left corner", || (0, 6)),
        ("top right corner", || (14, 0)),
        ("bottom, last full week", || (13, 6)),
        ("fourth row, card above", || (8, 3)),
        ("third row, card below", || (11, 2)),
        ("no activity", || (3, 4)),
        ("stats-cache only, sessions known", || {
            let date = (Local::now() - chrono::Duration::days(OLD_DAY)).date_naive();
            let date = claude_usage::format::day_date(date);
            find_day(0, |d| d.date == date.as_str() && d.sessions == "3")
        }),
        ("stats-cache only, sessions not known", || {
            find_day(0, |d| d.sessions.is_empty() && !d.tokens.is_empty())
        }),
    ];
    for (name, pick) in days {
        s = s
            .then(60, move || {
                let (week, row) = pick();
                point_day(week, row);
            })
            .then(60, move || {
                let (week, row) = pick();
                check_day(name, week, row);
                snap(&format!("43-day-{}", name.replace([' ', ','], "-")), ui().window());
            });
    }
    s = s
        .then(60, || {
            // None on a Saturday: then the space below the last day.
            let cells = ui().get_heat_cells();
            let i = (0..cells.row_count()).find(|&i| cells.row_data(i).is_some_and(|d| d.level < 0));
            let i = i.unwrap_or(15 * 7);
            point_day(i / 7, i % 7);
        })
        .then(60, || {
            check_no_details("a day to come");
            snap("43-day-to-come", ui().window());
            point_day(11, 2);
        })
        .then(60, || {
            check(details(ACTIVITY_CARD).is_some(), "card not back");
            leave(ui().window());
        })
        .then(60, move || {
            check_no_details("pointer out of the window");
            quiet("all moves");
            ui().global::<Theme>().invoke_toggle();
            point_day(11, 2);
        })
        .then(600, || {
            check_day("dark", 11, 2);
            snap("43-day-dark", ui().window());
            ui().global::<Theme>().invoke_toggle();
        })
        .then(600, || begin(44, "Idle on the heatmap"));
    s = idle_cpu(s, "pointer still on a day");
    s = s.then(0, || {
        // 45. A double-click on a chart still collapses, and the
        // card is gone when the window opens again.
        begin(45, "Collapse from a chart");
        double_click(ui().window(), (HEAT.0 + 100.0, HEAT.1 + 60.0));
    })
    .then(60, || snap("45-collapsing", ui().window()))
    .then(900, || {
        check(pill::folded(), "heatmap: not collapsed");
        pill::expand(&ui());
    })
    .then(1600, || {
        check_no_details("opened again");
        click(ui().window(), USAGE_TAB);
    })
    .then(1200, || double_click(ui().window(), (CHART.0 + 150.0, CHART.1 + 50.0)))
    .then(900, || {
        check(pill::folded(), "chart: not collapsed");
        pill::expand(&ui());
    })
    .then(1600, || {
        check_no_details("opened again");
        point_chart(0.3, 40.0);
    })
    .then(60, || {
        check_chart("pointed at again", 0.3);
        leave(ui().window());
    });
    beside_the_guide(card_levels(s))
        .then(0, || {
            check_real_untouched();
            finish();
        })
        .play();
}

/// Tells the widget's own hidden window that the screens changed.
fn screen_message() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_DISPLAYCHANGE};
    match place::screens_window() {
        Some(hwnd) => unsafe {
            SendMessageW(hwnd, WM_DISPLAYCHANGE, Some(WPARAM(32)), Some(LPARAM(0)));
        },
        None => check(false, "no hidden window for screen changes"),
    }
}
