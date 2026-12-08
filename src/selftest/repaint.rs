//! `--selftest repaint` (steps 97-98): what the pointer leaves behind on the
//! Models chart.
//!
//! The real window draws with Slint's software renderer into a reused
//! buffer (softbuffer's age 1, `RepaintBufferType::ReusedBuffer`): each
//! frame repaints only the parts that changed, and only those parts are
//! copied to the screen. Anything a frame draws wrongly, or not at all,
//! stays on the screen until that part is repainted.
//!
//! The real window's buffer cannot be read back (`take_snapshot` draws a new
//! frame from nothing), so this mode runs the same main window on the same
//! renderer, offscreen in this process: a `MinimalSoftwareWindow` with a
//! reused buffer, as the real one, and a copy of the screen that takes only
//! each frame's damage. Slint's timers run on the same made-up clock as the
//! app's animations, and the tank view's waves move, as after the panel
//! opened: other parts of the window change in the same frames, so the
//! dirty region has several rectangles. The pointer moves over the chart
//! step by step through Slint's own events; every few steps the buffer and
//! the screen, as the partial frames left them, are compared with a frame
//! drawn from nothing at that moment. They must be identical, pixel for
//! pixel: Standard and Spacious, tank and bar view, light and dark, at 100,
//! 125 and 150 %, and each range of the chart (All time, Last 30 days, Last
//! 7 days).
//!
//! It found Slint 1.19.1 drawing a path into each rectangle of the dirty
//! region, which may overlap: translucent paths were blended twice there
//! (vendor/README.md). A difference is reported with the first wrong pixel,
//! the step that last repainted it and every frame's damage since the last
//! whole frame.
//!
//! `SELFTEST_REPAINT_REAL=1` uses the real usage history in
//! `~/.claude/projects` (read only) instead of the "Main" demo's.
//! Nothing is written but `target/selftest/` (report, pictures of a
//! difference and of the chart under the pointer at 125 %); no real window
//! opens.

use super::{begin, check, dir, note, with_step};
use crate::{app, demo, fold, motion, prefs, AppWindow, Clock, Theme};
use claude_usage::settings::WidgetSize::{self, Spacious, Standard};
use claude_usage::store::Range;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, SoftwareRenderer,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct Offscreen {
    windows: Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>,
}

impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        // As the real window once its buffer is reused (softbuffer's age 1).
        let w = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
        self.windows.borrow_mut().push(w.clone());
        Ok(w)
    }

    // Slint's timers and animations run on the same made-up time as the
    // app's own clock, so the waves' timer fires between the steps.
    fn duration_since_start(&self) -> std::time::Duration {
        std::time::Duration::from_millis(NOW.with(|n| n.get()).max(0) as u64)
    }
}

thread_local! {
    /// Fake time of the app's own animation clock (src/motion.rs).
    static NOW: Cell<i64> = const { Cell::new(0) };
}

/// Moves the animation clock on by `ms` and runs one frame of it.
fn wait(ms: i64) {
    slint::platform::update_timers_and_animations();
    let now = NOW.with(|n| {
        n.set(n.get() + ms);
        n.get()
    });
    motion::set_fake_now(now);
    motion::tick();
    slint::platform::update_timers_and_animations();
}

/// The window, its buffer as the partial frames left it, what the screen
/// shows, and its size.
struct Screen {
    win: Rc<MinimalSoftwareWindow>,
    buffer: Vec<PremultipliedRgbaColor>,
    /// Only the parts each frame names as changed are copied from the
    /// buffer to the screen (softbuffer's `present_with_damage`: a BitBlt
    /// of each rectangle).
    shown: Vec<PremultipliedRgbaColor>,
    /// For each pixel, the step whose frame last repainted it (0: none
    /// since the last whole frame), and each frame's damage rectangles.
    covered: Vec<u32>,
    damage: Vec<String>,
    step: u32,
    width: usize,
    height: usize,
}

impl Screen {
    /// A partial frame into the kept buffer, as the real window draws one.
    /// `true`: something was drawn.
    fn frame(&mut self) -> bool {
        let (buffer, shown, width) = (&mut self.buffer, &mut self.shown, self.width);
        let (covered, damage, step) = (&mut self.covered, &mut self.damage, self.step);
        self.win.draw_if_needed(|r: &SoftwareRenderer| {
            let region = r.render(buffer, width);
            let mut rects = Vec::new();
            for (pos, size) in region.iter() {
                rects.push(format!("{},{} {}x{}", pos.x, pos.y, size.width, size.height));
                let (x, y) = (pos.x.max(0) as usize, pos.y.max(0) as usize);
                let w = (size.width as usize).min(width.saturating_sub(x));
                for row in y..(y + size.height as usize).min(buffer.len() / width) {
                    let at = row * width + x;
                    shown[at..at + w].copy_from_slice(&buffer[at..at + w]);
                    covered[at..at + w].fill(step);
                }
            }
            damage.push(format!("step {step}: {}", rects.join(", ")));
        })
    }

    /// The same moment drawn from nothing, into a new buffer. The renderer
    /// forgets what it drew before, so the next frame is a whole one again.
    fn fresh(&self) -> Vec<PremultipliedRgbaColor> {
        let mut out = vec![PremultipliedRgbaColor::default(); self.width * self.height];
        self.win.request_redraw();
        self.win.draw_if_needed(|r: &SoftwareRenderer| {
            r.set_repaint_buffer_type(RepaintBufferType::NewBuffer);
            r.render(&mut out, self.width);
            r.set_repaint_buffer_type(RepaintBufferType::ReusedBuffer);
        });
        out
    }

    /// Sizes the window to its content at `scale` and draws it whole.
    fn reset(&mut self, ui: &AppWindow, scale: f32) {
        self.win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        wait(16);
        let w = (ui.get_content_width() * scale).round() as u32;
        let h = (ui.get_content_height() * scale).round() as u32;
        self.win.set_size(slint::WindowSize::Physical(slint::PhysicalSize::new(w, h)));
        wait(16);
        (self.width, self.height) = (w as usize, h as usize);
        self.buffer = self.fresh();
        self.shown = self.buffer.clone();
        self.forget();
    }

    /// After a whole frame: nothing repainted since.
    fn forget(&mut self) {
        self.covered = vec![0; self.width * self.height];
        self.damage.clear();
    }

    fn pointer(&self, at: (f32, f32)) {
        self.win.dispatch_event(WindowEvent::PointerMoved {
            position: LogicalPosition::new(at.0, at.1),
        });
    }
}

/// One layout to check.
#[derive(Clone, Copy)]
struct Case {
    size: WidgetSize,
    bar: bool,
    dark: bool,
    scale: f32,
    range: Range,
}

impl Case {
    fn name(&self) -> String {
        format!(
            "{}-{}-{}-{}-{}",
            if self.size == Spacious { "spacious" } else { "standard" },
            match self.range {
                Range::AllTime => "all",
                Range::Last30Days => "30d",
                Range::Last7Days => "7d",
            },
            if self.bar { "bar" } else { "tank" },
            if self.dark { "dark" } else { "light" },
            (self.scale * 100.0).round()
        )
    }
}

/// Runs the whole mode; the process's exit code.
pub fn run() -> i32 {
    let windows = Rc::new(RefCell::new(Vec::new()));
    if slint::platform::set_platform(Box::new(Offscreen { windows: windows.clone() })).is_err() {
        return 1;
    }
    // Defaults, never saved.
    prefs::load(true);
    let Ok(ui) = AppWindow::new() else { return 1 };
    motion::set_fake_now(0);
    motion::wire!(&ui);
    fold::wire(&ui);
    crate::wave::wire(&ui);
    let Some(d) = demo::parse("main") else { return 1 };
    let state = app::App::new(&ui, d.limits, Default::default(), false);
    // SELFTEST_REPAINT_REAL=1: the real usage history, read only (no
    // cache written), instead of the "Main" demo's.
    let store = if std::env::var_os("SELFTEST_REPAINT_REAL").is_some() {
        let mut store = claude_usage::store::UsageStore::new();
        if let Some(root) = dirs::home_dir().map(|h| h.join(".claude").join("projects")) {
            store.add(claude_usage::collector::jsonl::JsonlReader::new().scan_dir(&root));
        }
        store
    } else {
        d.store
    };
    state.borrow_mut().set_store(store);
    if ui.show().is_err() {
        return 1;
    }
    let Some(win) = windows.borrow().first().cloned() else { return 1 };
    let mut screen = Screen {
        win,
        buffer: Vec::new(),
        shown: Vec::new(),
        covered: Vec::new(),
        damage: Vec::new(),
        step: 0,
        width: 0,
        height: 0,
    };
    wait(5_000);

    let mut num = 97;
    for size in [Standard, Spacious] {
        begin(num, if size == Standard { "Models chart hover leaves nothing behind: Standard" } else { "Models chart hover leaves nothing behind: Spacious" });
        num += 1;
        for bar in [false, true] {
            for dark in [false, true] {
                for scale in [1.0, 1.25, 1.5] {
                    for range in [Range::AllTime, Range::Last30Days, Range::Last7Days] {
                        let case = Case { size, bar, dark, scale, range };
                        set_layout(&ui, &state, case);
                        sweep(&ui, &mut screen, case);
                    }
                }
            }
        }
    }
    let ok = super::write_report("repaint");
    let _ = ui.hide();
    if ok {
        0
    } else {
        1
    }
}

fn set_layout(ui: &AppWindow, state: &Rc<RefCell<app::App>>, case: Case) {
    prefs::update(|s| s.size = case.size);
    crate::show_size(ui, case.size);
    ui.set_bar_view(case.bar);
    ui.global::<Theme>().set_dark(case.dark);
    ui.global::<Clock>().set_theme(if case.dark { 1.0 } else { 0.0 });
    state.borrow_mut().relayout();
    // The range button cycles All time, Last 30 days, Last 7 days.
    for _ in 0..3 {
        if ui.get_range_label() == case.range.label() {
            break;
        }
        ui.invoke_cycle_range();
    }
    check(ui.get_range_label() == case.range.label(), format!("{}: range not set", case.name()));
    ui.window().dispatch_event(WindowEvent::PointerExited);
    // The charts replay after a change of layout: let them finish.
    wait(16);
    ui.invoke_replay();
    for _ in 0..200 {
        wait(16);
    }
    // The waves of the tank view move while the pointer is on the chart,
    // as after the panel opened: other parts of the window change in the
    // same frames.
    ui.global::<crate::Waves>().invoke_stir(-1);
}

fn top_line(screen: &Screen, plot: f32, drop: f32, case: Case) -> Option<(usize, usize)> {
    let pixel = |x: usize, y: usize| {
        let p = screen.buffer[y * screen.width + x];
        [p.red, p.green, p.blue]
    };
    find_chart((screen.width, screen.height), pixel, plot, drop, case.dark, case.scale)
}

/// The chart's top grid line (its highest value) in a picture of the
/// window `size` big: the left end of the plot and the line's row, in
/// physical pixels. It is the topmost row of dots in the grid's colour that
/// spans the plot, with the middle line half the `drop` lower. (The zero
/// line is under the lines of models with little use, so it cannot be found
/// by colour.) Also used by `--selftest hover`.
pub fn find_chart(
    size: (usize, usize),
    pixel: impl Fn(usize, usize) -> [u8; 3],
    plot: f32,
    drop: f32,
    dark: bool,
    scale: f32,
) -> Option<(usize, usize)> {
    let (width, height) = size;
    let grid: [i32; 3] = if dark { [0x55, 0x55, 0x5D] } else { [0xCF, 0xCF, 0xC9] };
    let card: [i32; 3] = if dark { [0x23, 0x23, 0x26] } else { [0xF7, 0xF7, 0xF5] };
    let span = plot * scale;
    let dots = plot / 3.1;
    // A dot's pixels, also where a 2 px dot's round corners are lighter.
    let dot = |x: usize, y: usize| {
        let c = pixel(x, y);
        (0..3).all(|i| (c[i] as i32 - grid[i]).abs() <= (grid[i] - card[i]).abs() * 2 / 5 + 2)
    };
    // The right end of a dotted line in row `y` (nothing is right of the
    // line in its row; the lines of the models cross it, and a label may be
    // left of it) and whether it has the dots of one.
    let line = |y: usize| -> Option<usize> {
        if y >= height {
            return None;
        }
        let last = (0..width).rev().find(|&x| dot(x, y))?;
        let first = last as f32 - span - 1.0;
        let n = (0..=last).filter(|&x| x as f32 >= first && dot(x, y)).count() as f32;
        (n >= 0.6 * dots && n <= 2.0 * dots * scale.max(1.0)).then_some(last)
    };
    for y in 0..height {
        let Some(last) = line(y) else { continue };
        // The middle line, half the drop lower, ends at the same place.
        let mid = y as f32 + drop / 2.0 * scale;
        let found = [mid.floor() as usize, mid.ceil() as usize, mid.round() as usize + 1]
            .into_iter()
            .any(|m| line(m).is_some_and(|l| l.abs_diff(last) <= 2));
        if found {
            // The last dot (ui/models.slint, `DottedLine`) is the n-th,
            // `round(n * 3.1 px)` from the plot's left, a pixel (or two) wide.
            let n = (plot / 3.1).floor();
            let dot = scale.round().max(1.0);
            let left = last as f32 + 1.0 - dot - (n * 3.1 * scale).round();
            return Some((left.max(0.0) as usize, y));
        }
    }
    None
}

/// The pointer's way over the chart: along it in uneven steps, up and down,
/// out of it and back in, and jumps across it.
fn path(left: f32, right: f32, zero: f32) -> Vec<Option<(f32, f32)>> {
    let mut out = Vec::new();
    let mut x = left + 1.0;
    let mut i = 0;
    while x < right {
        let y = zero - 20.0 - 14.0 * ((i % 5) as f32);
        out.push(Some((x, y)));
        x += [2.3, 4.1, 1.7, 6.6][i % 4];
        i += 1;
    }
    // Out to the right, back in from below, then jumps.
    out.push(Some((right + 20.0, zero - 40.0)));
    out.push(None);
    for (k, f) in [0.9, 0.1, 0.55, 0.3, 0.97, 0.02, 0.7].into_iter().enumerate() {
        out.push(Some((left + (right - left) * f, zero - 10.0 - 9.0 * k as f32)));
    }
    out.push(None);
    out
}

fn sweep(ui: &AppWindow, screen: &mut Screen, case: Case) {
    let name = case.name();
    screen.reset(ui, case.scale);
    let chart = ui.get_chart();
    let plot = chart.width - 34.0;
    let drop = chart.height - 12.0;
    let Some((left, top)) = top_line(screen, plot, drop, case) else {
        check(false, format!("{name}: the chart's grid was not found"));
        save_pair(&name, screen, &screen.buffer, &screen.buffer);
        return;
    };
    // From the highest value down to 0 (`drop` in ui/models.slint).
    let left = left as f32 / case.scale;
    let zero = top as f32 / case.scale + drop;
    let right = left + plot;

    let (mut frames, mut checks) = (0, 0);
    // Checks that differ, and the first difference: in the buffer, and on
    // the screen.
    let mut bad = [0, 0];
    let mut first: [Option<String>; 2] = [None, None];
    for (step, at) in path(left, right, zero).into_iter().enumerate() {
        match at {
            Some(p) => screen.pointer(p),
            None => screen.win.dispatch_event(WindowEvent::PointerExited),
        }
        wait(16);
        screen.step = step as u32 + 1;
        if screen.frame() {
            frames += 1;
        }
        // Every few steps, and at the end of each way: as from nothing?
        if step % 6 == 5 || at.is_none() {
            checks += 1;
            let fresh = screen.fresh();
            for (k, (what, kept)) in [("buffer", &screen.buffer), ("screen", &screen.shown)].into_iter().enumerate() {
                let (count, (x0, y0, x1, y1)) = differ(kept, &fresh, screen.width);
                if count == 0 {
                    continue;
                }
                bad[k] += 1;
                if k == 0 && first[0].is_none() {
                    // Was the first wrong pixel in a frame's damage, and
                    // which frames since the last whole one?
                    if let Some(i) = (0..fresh.len()).find(|&i| {
                        let (p, q) = (kept[i], fresh[i]);
                        (p.red, p.green, p.blue, p.alpha) != (q.red, q.green, q.blue, q.alpha)
                    }) {
                        note(format!(
                            "{name}: first wrong pixel {},{} (physical) last repainted at step {} (0: not since the last whole frame)",
                            i % screen.width,
                            i / screen.width,
                            screen.covered[i]
                        ));
                        for d in &screen.damage {
                            note(format!("{name}: {d}"));
                        }
                    }
                }
                if first[k].is_none() {
                    let l = |v: usize| v as f32 / case.scale;
                    first[k] = Some(format!(
                        "{what}: first after step {step}: {count} px in x {:.0}-{:.0}, y {:.0}-{:.0} (logical)",
                        l(x0),
                        l(x1),
                        l(y0),
                        l(y1)
                    ));
                    save_pair(&format!("{name}-{what}"), screen, kept, &fresh);
                }
            }
            // Go on from the right picture, as a whole frame would.
            screen.buffer = fresh.clone();
            screen.shown = fresh;
            screen.forget();
        }
    }
    // A picture of the chart under the pointer, for a look.
    if case.scale == 1.25 {
        screen.pointer((left + plot * 0.5, zero - 30.0));
        wait(16);
        screen.frame();
        let fresh = screen.fresh();
        save_pair(&format!("{name}-hover"), screen, &fresh, &fresh);
        screen.buffer = fresh.clone();
        screen.shown = fresh;
        screen.win.dispatch_event(WindowEvent::PointerExited);
        wait(16);
        screen.frame();
    }
    let at = format!("plot {left:.0}-{right:.0}, zero line at y {zero:.1}, {frames} partial frames, {checks} checks");
    if bad == [0, 0] {
        note(format!("{name}: {at}: buffer and screen identical to a whole frame"));
    } else {
        let what: Vec<String> = first.into_iter().flatten().collect();
        check(
            false,
            format!("{name}: {at}: {} differ in the buffer, {} on the screen; {}", bad[0], bad[1], what.join("; ")),
        );
    }
}

/// Pixels that differ, and the rectangle around them (physical).
fn differ(a: &[PremultipliedRgbaColor], b: &[PremultipliedRgbaColor], width: usize) -> (usize, (usize, usize, usize, usize)) {
    let mut count = 0;
    let mut rect = (usize::MAX, usize::MAX, 0, 0);
    for (i, (p, q)) in a.iter().zip(b).enumerate() {
        if (p.red, p.green, p.blue, p.alpha) != (q.red, q.green, q.blue, q.alpha) {
            count += 1;
            let (x, y) = (i % width, i / width);
            rect = (rect.0.min(x), rect.1.min(y), rect.2.max(x), rect.3.max(y));
        }
    }
    (count, rect)
}

/// `repaint-<case>-<buffer|screen>.png`: the buffer or the screen as the
/// partial frames left them, the frame from nothing, and the pixels that differ (red; 8 times as bright where the
/// difference is small).
fn save_pair(name: &str, screen: &Screen, kept: &[PremultipliedRgbaColor], fresh: &[PremultipliedRgbaColor]) {
    let (w, h) = (screen.width, screen.height);
    let gap = 8;
    let total = 3 * w + 2 * gap;
    let mut rgb = vec![0x80u8; total * h * 3];
    let mut put = |x: usize, y: usize, c: [u8; 3]| {
        let i = (y * total + x) * 3;
        rgb[i..i + 3].copy_from_slice(&c);
    };
    for y in 0..h {
        for x in 0..w {
            let (p, q) = (kept[y * w + x], fresh[y * w + x]);
            put(x, y, [p.red, p.green, p.blue]);
            put(w + gap + x, y, [q.red, q.green, q.blue]);
            let d = [p.red.abs_diff(q.red), p.green.abs_diff(q.green), p.blue.abs_diff(q.blue)];
            let m = *d.iter().max().unwrap_or(&0);
            let c = if m == 0 { [q.red / 3, q.green / 3, q.blue / 3] } else { [255, (255 - (m as u32 * 8).min(255)) as u8, 0] };
            put(2 * (w + gap) + x, y, c);
        }
    }
    let file = format!("repaint-{name}.png");
    let saved = (|| -> Result<(), Box<dyn std::error::Error>> {
        std::fs::create_dir_all(dir())?;
        let out = std::io::BufWriter::new(std::fs::File::create(dir().join(&file))?);
        let mut enc = png::Encoder::new(out, total as u32, h as u32);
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
