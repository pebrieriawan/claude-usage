//! Offscreen render test: both windows drawn by Slint's software
//! renderer into memory, with no real window and no screen capture. The
//! animation clock (src/motion.rs) runs on a time set by hand, so each
//! frame is an exact moment of an animation. A handful of frames are written as PNG strips to
//! `target/offscreen/` for a look, and the time to draw a frame is printed.
//!
//! `cargo test offscreen -- --nocapture`

use crate::{app, demo, fold, motion, AppWindow, Clock, PillWindow, Tab, Theme};
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Platform, WindowAdapter, WindowEvent};
use slint::ComponentHandle;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// The test machine's display scale (125 %), as the screenshots in tests/look.
const SCALE: f32 = 1.25;

struct Offscreen {
    windows: Rc<RefCell<Vec<Rc<MinimalSoftwareWindow>>>>,
}

impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        let w = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        self.windows.borrow_mut().push(w.clone());
        Ok(w)
    }
}

/// One drawn frame, premultiplied RGBA.
struct Frame {
    width: u32,
    height: u32,
    pixels: Vec<PremultipliedRgbaColor>,
}

/// Draws `win` at `size` (physical pixels).
fn draw(win: &MinimalSoftwareWindow, size: (u32, u32)) -> Frame {
    win.set_size(slint::WindowSize::Physical(slint::PhysicalSize::new(size.0, size.1)));
    slint::platform::update_timers_and_animations();
    let mut pixels = vec![PremultipliedRgbaColor::default(); (size.0 * size.1) as usize];
    win.request_redraw();
    win.draw_if_needed(|r| {
        r.render(&mut pixels, size.0 as usize);
    });
    Frame {
        width: size.0,
        height: size.1,
        pixels,
    }
}

/// Writes frames side by side over a desktop-grey background.
fn save_strip(name: &str, frames: &[Frame], bg: [u8; 3]) {
    let gap = 8;
    let width: u32 = frames.iter().map(|f| f.width + gap).sum::<u32>() + gap;
    let height = frames.iter().map(|f| f.height).max().unwrap_or(0) + 2 * gap;
    let mut rgb = vec![0u8; (width * height * 3) as usize];
    for px in rgb.chunks_mut(3) {
        px.copy_from_slice(&bg);
    }
    let mut left = gap;
    for f in frames {
        for y in 0..f.height {
            for x in 0..f.width {
                let p = f.pixels[(y * f.width + x) as usize];
                let i = (((y + gap) * width + left + x) * 3) as usize;
                let a = 255 - p.alpha as u32;
                rgb[i] = (p.red as u32 + bg[0] as u32 * a / 255) as u8;
                rgb[i + 1] = (p.green as u32 + bg[1] as u32 * a / 255) as u8;
                rgb[i + 2] = (p.blue as u32 + bg[2] as u32 * a / 255) as u8;
            }
        }
        left += f.width + gap;
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/offscreen");
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::File::create(dir.join(format!("{name}.png"))).unwrap();
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&rgb).unwrap();
}

/// Moves the animation clock to `ms` and runs one frame of it.
fn at(ms: i64) {
    // Runs pending `changed` handlers first (they start animations, at the
    // time set before).
    slint::platform::update_timers_and_animations();
    motion::set_fake_now(ms);
    motion::tick();
}

/// Physical size of a window whose logical size is given.
fn phys(w: f32, h: f32) -> (u32, u32) {
    ((w * SCALE).round() as u32, (h * SCALE).round() as u32)
}

#[test]
fn offscreen() {
    let windows = Rc::new(RefCell::new(Vec::new()));
    slint::platform::set_platform(Box::new(Offscreen {
        windows: windows.clone(),
    }))
    .unwrap();

    let ui = AppWindow::new().unwrap();
    let pill = PillWindow::new().unwrap();
    motion::set_fake_now(0);
    motion::wire!(&ui);
    fold::wire(&ui);
    motion::wire!(&pill);
    let (main_win, pill_win) = {
        let w = windows.borrow();
        (w[0].clone(), w[1].clone())
    };
    for w in [&main_win, &pill_win] {
        w.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: SCALE,
        });
    }

    // Data of the "Main" demo: session 10 %, week 98 %.
    let d = demo::parse("main").unwrap();
    let state = app::App::new(&ui, d.limits, Default::default(), false);
    state.borrow_mut().set_store(d.store);
    pill.set_session(ui.get_session());
    pill.set_week(ui.get_week());
    ui.show().unwrap();
    pill.show().unwrap();

    // Settles every animation started so far.
    let mut now = 10_000;
    at(now);
    // The window's height follows its content: use what Slint asks for.
    let main_size = {
        let s = main_win.size();
        if s.height > 0 {
            (s.width, s.height)
        } else {
            phys(350.0, 755.0)
        }
    };
    let pill_size = phys(216.0, 78.0);
    let light_bg = [0xE9, 0xE9, 0xEC];

    // Collapse: the panel shrinks into its top-right corner; the pill grows
    // in after 120 ms. Frames at 0, 120, 240, 380 ms (main) and 120, 240,
    // 460 ms (pill), then the expand halfway.
    let mut frames = vec![draw(&main_win, main_size)];
    assert!(fold::start(&ui, (main_size.0 as f32, 0.0)), "no picture of the panel");
    ui.invoke_fold(true);
    pill.invoke_appear(true);
    pill.invoke_replay();
    at(now);
    for t in [120, 240, 380] {
        at(now + t);
        frames.push(draw(&main_win, main_size));
    }
    save_strip("collapse-main", &frames, light_bg);
    let mut frames = Vec::new();
    for t in [120, 240, 460, 900] {
        at(now + t);
        frames.push(draw(&pill_win, pill_size));
    }
    save_strip("collapse-pill", &frames, light_bg);

    // Expand: halfway (190 ms) and done.
    now += 2_000;
    at(now);
    ui.invoke_fold(false);
    pill.invoke_appear(false);
    ui.invoke_replay();
    at(now);
    let mut frames = Vec::new();
    for t in [190, 1_000] {
        at(now + t);
        frames.push(draw(&main_win, main_size));
    }
    save_strip("expand-main", &frames, light_bg);
    ui.set_folding(false);
    fold::clear();

    // Pill in the dark theme, as the design.
    now += 2_000;
    pill.global::<Theme>().set_dark(true);
    pill.global::<Clock>().set_theme(1.0);
    pill.invoke_appear(true);
    pill.invoke_replay();
    at(now + 2_000);
    save_strip(
        "pill-dark",
        &[draw(&pill_win, pill_size)],
        [0x12, 0x12, 0x14],
    );
    pill.global::<Theme>().set_dark(false);
    pill.global::<Clock>().set_theme(0.0);

    // ⋮ menu opening: 0, 60, 200 ms.
    now += 4_000;
    at(now);
    ui.set_menu_open(true);
    at(now);
    let mut frames = Vec::new();
    for t in [0, 60, 200] {
        at(now + t);
        frames.push(draw(&main_win, main_size));
    }
    ui.set_menu_open(false);
    save_strip("menu-open", &frames, light_bg);

    // Theme switch: colours halfway (160 ms) and done; the new icon spins
    // in. Each frame repaints the whole window: time them.
    now += 2_000;
    at(now);
    ui.global::<Theme>().invoke_toggle();
    let mut frames = Vec::new();
    let started = Instant::now();
    let mut count = 0;
    for t in (0..=320).step_by(16) {
        at(now + t);
        let f = draw(&main_win, main_size);
        count += 1;
        if t == 80 || t == 160 || t == 320 {
            frames.push(f);
        }
    }
    let per_frame = started.elapsed() / count;
    save_strip("theme-fade", &frames, light_bg);
    println!(
        "Theme fade: {count} frames, {:.2} ms per frame offscreen ({}x{} px)",
        per_frame.as_secs_f64() * 1000.0,
        main_size.0,
        main_size.1
    );
    // Only optimised code says anything about speed (debug: ~16 ms,
    // release: ~2 ms).
    if !cfg!(debug_assertions) {
        assert!(per_frame < Duration::from_millis(16), "{per_frame:?}");
    }

    // Stats tab: heatmap columns coming in (300 ms) and done.
    now += 2_000;
    at(now);
    ui.set_tab(Tab::Stats);
    at(now);
    let mut frames = Vec::new();
    for t in [300, 1_000] {
        at(now + t);
        let s = main_win.size();
        let size = if s.height > 0 { (s.width, s.height) } else { main_size };
        frames.push(draw(&main_win, size));
    }
    save_strip("stats-heatmap", &frames, [0x12, 0x12, 0x14]);

    // Tanks: filling up (0, 150, 900 ms).
    now += 2_000;
    ui.global::<Theme>().set_dark(false);
    ui.global::<Clock>().set_theme(0.0);
    ui.set_tab(Tab::Usage);
    at(now);
    let mut frames = Vec::new();
    for t in [0, 150, 900] {
        at(now + t);
        frames.push(draw(&main_win, main_size));
    }
    save_strip("tank-fill", &frames, light_bg);

    // Idle: nothing left to draw once the clock is past every animation.
    now += 2_000;
    at(now + 5_000);
    let _ = draw(&main_win, main_size);
    assert!(!main_win.draw_if_needed(|_| {}), "idle window still redraws");

    // Nothing runs and the frame timer is off (fake time never starts it).
    assert!(!motion::tick(), "an animation is still running when idle");
    assert!(!motion::running(), "frame timer still on");
}
