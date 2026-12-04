//! `--selftest look` (steps 59-66): the menu's two pages, the
//! widget sizes, every banner, Lock position, Collapse to pill and the scale
//! that follows the screen.
//!
//! The screen is a made-up one (`window::FAKE_SCREEN`), so each picture has the
//! pixels of its PNG in tests/look. Both are saved side by side
//! (`target/selftest/60-*.png`): ours, the design's. Fonts differ (Segoe UI
//! here, Inter there), so the check is on size and on the share of pixels that
//! are far apart.

use super::*;
use crate::window::{FakeScreen, FAKE_SCREEN};
use crate::{prefs, scale};
use claude_usage::collector::jsonl::UsageEvent;
use claude_usage::collector::limits::{Limits, Window};
use claude_usage::notice;
use claude_usage::settings::WidgetSize;
use claude_usage::watcher::Change;

/// 100 %, with room for every size.
const ROOMY: FakeScreen = ((0, 0, 1920, 1040), 1.0);
/// Share of pixels that may differ strongly from the design's.
const FAR_APART: f64 = 0.10;

// Rows of the menu (the PNGs' y; x in the middle).
const X: f32 = 256.0;
const SIZE: f32 = 167.0;
const LOCK: f32 = 266.0;
const COLLAPSE: f32 = 298.0;
const SETTINGS: f32 = 339.0;
const BACK: f32 = 77.0;
const STARTUP: f32 = 144.0;
const PLAYFUL: f32 = 176.0;

fn menu(y: f32) {
    click(ui().window(), (X, y));
}

fn rgb(win: &slint::Window) -> Option<(u32, u32, Vec<u8>)> {
    let b = win.take_snapshot().ok()?;
    let bg = [0xE9u32, 0xE9, 0xEC];
    let px = b.as_slice().iter().flat_map(|p| {
        let a = p.a as u32;
        let on = |c: u8, b: u32| ((c as u32 * a + b * (255 - a) + 127) / 255) as u8;
        [on(p.r, bg[0]), on(p.g, bg[1]), on(p.b, bg[2])]
    });
    Some((b.width(), b.height(), px.collect()))
}

fn design(name: &str) -> Option<(u32, u32, Vec<u8>)> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/look").join(name);
    let mut dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let i = r.next_frame(&mut buf).ok()?;
    let n = i.color_type.samples();
    let px = buf[..i.buffer_size()].chunks_exact(n).flat_map(|p| [p[0], p[n.min(3) / 2], p[n.min(3) - 1]]);
    Some((i.width, i.height, px.collect()))
}

/// The main window next to the design's picture of the same state.
fn compare(name: &str) {
    motion::record::skip_next();
    let (Some(a), Some(b)) = (rgb(ui().window()), design(&format!("{name}.png"))) else {
        check(false, format!("{name}: no picture"));
        return;
    };
    let (w, h) = (a.0.min(b.0), a.1.min(b.1));
    let at = |p: &(u32, u32, Vec<u8>), x: u32, y: u32| {
        let i = ((y * p.0 + x) * 3) as usize;
        [p.2[i], p.2[i + 1], p.2[i + 2]]
    };
    let far = (0..w * h)
        .filter(|i| {
            let (p, q) = (at(&a, i % w, i / w), at(&b, i % w, i / w));
            p.iter().zip(q).any(|(p, q)| p.abs_diff(q) > 64)
        })
        .count() as f64
        / (w * h) as f64;
    note(format!("{name}: {}x{} (design {}x{}), {:.1}% far apart", a.0, a.1, b.0, b.1, far * 100.0));
    // Text is a little higher or lower in the other font.
    check(a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 14, format!("{name}: another size than the design"));
    check(far <= FAR_APART, format!("{name}: does not look like the design"));

    let gap = 12;
    let (tw, th) = (a.0 + gap + b.0, a.1.max(b.1));
    let mut out = vec![0x80u8; (tw * th * 3) as usize];
    for (p, left) in [(&a, 0), (&b, a.0 + gap)] {
        for y in 0..p.1 {
            let to = ((y * tw + left) * 3) as usize;
            let from = (y * p.0 * 3) as usize;
            let n = (p.0 * 3) as usize;
            out[to..to + n].copy_from_slice(&p.2[from..from + n]);
        }
    }
    save(&format!("60-{name}.png"), tw, th, &out);
}

fn save(file: &str, w: u32, h: u32, rgb: &[u8]) {
    let done = (|| -> Result<(), Box<dyn std::error::Error>> {
        let out = std::io::BufWriter::new(std::fs::File::create(dir().join(file))?);
        let mut enc = png::Encoder::new(out, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(rgb)?;
        Ok(())
    })();
    match done {
        Ok(()) => with_step(|s| s.pngs.push(file.into())),
        Err(e) => check(false, format!("PNG {file}: {e}")),
    }
}

/// Limits as from the bridge: percentages, and minutes to the resets.
fn give(session: f32, s_mins: i64, week: f32, w_mins: i64) {
    let now = app::now();
    let w = |used_pct, mins: i64| {
        Some(Window { used_pct, resets_at: now + chrono::Duration::seconds(mins * 60 - 20) })
    };
    let l = Limits { five_hour: w(session, s_mins), seven_day: w(week, w_mins), updated_at: now };
    app::with_app(|a| a.apply(Change::Limits(Some(l))));
}

const DAY: i64 = 24 * 60;

/// The banner of the design's pictures, where nothing is the matter.
fn calm() {
    give(10.0, 4, 45.0, 3 * DAY);
}

/// The same, after any green line: the clock's jumps end limits too.
fn settle() {
    calm();
    pass(notice::RESET_SECS + 1);
    calm();
}

/// Moves the widget's clock on.
fn pass(secs: i64) {
    app::CLOCK_OFFSET.with(|o| o.set(o.get() + chrono::Duration::seconds(secs)));
    app::with_app(app::App::wake);
}

thread_local! {
    /// Pictures of the banners, for one tall picture.
    static BANNERS: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

/// The banner's picture at 100 %: 340 × 36 px, under the models.
fn keep_banner() {
    let Some((w, _, px)) = rgb(ui().window()) else { return };
    let crop = (654..690).flat_map(|y| {
        let i = ((y * w + 20) * 3) as usize;
        px[i..i + 340 * 3].to_vec()
    });
    BANNERS.with(|b| b.borrow_mut().push(crop.collect()));
}

/// The banner with each playful line, then with Playful messages off.
/// `make`: brings it about; the banner must not be showing before.
fn banner(level: i32, fun: &[&str], plain: &str, make: impl Fn()) {
    let clear = || {
        settle();
        check(alert().0 == 0, format!("{plain}: \"{}\" shows before", alert().1));
    };
    let lines = if fun.is_empty() { vec![plain] } else { fun.to_vec() };
    for (i, want) in lines.iter().enumerate() {
        clear();
        app::VARIANT.with(|v| v.set(Some(i)));
        make();
        check(alert() == (level, want.to_string()), format!("{:?} instead of \"{want}\"", alert()));
        // It keeps its line until it goes.
        app::VARIANT.with(|v| v.set(Some(i + 1)));
        app::with_app(app::App::wake);
        check(alert().1 == *want, format!("\"{want}\" turned into \"{}\"", alert().1));
        keep_banner();
    }
    playful(false);
    check(alert() == (level, plain.to_string()), format!("off: {:?} instead of \"{plain}\"", alert()));
    if !fun.is_empty() {
        keep_banner();
    }
    playful(true);
    note(format!("{} playful + \"{plain}\"", fun.len()));
}

/// "Playful messages", as the menu does it.
fn playful(on: bool) {
    if ui().get_playful() != on {
        ui().invoke_menu_action(crate::MenuAction::TogglePlayful);
    }
    check(saved().playful == on, "Playful messages not saved");
}

/// The session at 62 %, 25 minutes from its end.
fn rush() {
    give(31.5, 180, 45.0, 3 * DAY);
    pass(20 * 60);
    give(62.0, 160, 45.0, 3 * DAY);
}

fn use_claude() {
    let ts = app::now() - chrono::Duration::seconds(20);
    let e = UsageEvent { ts, session_id: format!("night-{}", ts.timestamp()), message: true, usage: None };
    app::with_app(|a| a.apply(Change::Events { events: vec![e], written: None }));
}

fn notices() {
    begin(62, "Banners");
    banner(2, &[], "Session limit reached · resets in 42m", || give(100.0, 42, 45.0, 3 * DAY));
    banner(2, &[], "Weekly limit almost reached · 2% left", || give(10.0, 4, 98.0, 3 * DAY));
    let offset = app::CLOCK_OFFSET.with(|o| o.get());
    banner(
        1,
        &[
            "Speedrun mode · session runs out in ~25m",
            "Easy, turbo · session runs out in ~25m",
            "Hot streak · session runs out in ~25m",
        ],
        "At this pace the session runs out in ~25m",
        rush,
    );
    settle();
    app::CLOCK_OFFSET.with(|o| o.set(offset));
    let day = app::now().format("%A").to_string();
    banner(
        1,
        &[
            "Payday energy · 60% of the week used",
            "Weekly budget on fast-forward · 60% used",
            &format!("60% gone by {day} · pace yourself"),
        ],
        &format!("60% of weekly limit used by {day}"),
        || give(10.0, 4, 60.0, 5 * DAY),
    );
    banner(
        1,
        &["Weekly limit getting cozy · 18% left", "Weekly running a bit low · 18% left"],
        "Weekly usage is getting high · 18% left",
        || give(10.0, 4, 82.0, DAY),
    );
    let reset = |week: bool| {
        give(10.0, if week { 4 } else { 1 }, 45.0, if week { 1 } else { 3 * DAY });
        pass(41);
    };
    let gone = || {
        pass(9);
        check(alert().0 != 3, "green line stays");
    };
    for (week, fun, plain) in [
        (false, ["Fresh session, full tank", "Session reset · clean slate"], "Session limit has reset"),
        (true, ["New week, clean slate", "Weekly limit reset · full tank"], "Weekly limit has reset"),
    ] {
        banner(3, &fun, plain, || reset(week));
        gone();
    }
    // Late at night, once, for a minute; not without playful messages.
    let late = "It's 2 AM · the bugs can wait till morning";
    for (i, want) in [late, "Night owl mode · still going at 2 AM"].iter().enumerate() {
        set_clock(i as i64, (2, 0, 0));
        settle();
        app::VARIANT.with(|v| v.set(Some(i)));
        playful(false);
        use_claude();
        check(alert().0 == 0, format!("off: {:?} at night", alert()));
        playful(true);
        check(alert() == (4, want.to_string()), format!("{:?} instead of \"{want}\"", alert()));
        keep_banner();
        pass(59);
        check(alert().0 == 4, "gone before a minute");
        pass(2);
        check(alert().0 == 0, format!("{:?} after a minute", alert()));
        pass(600);
        settle();
        use_claude();
        check(alert().0 == 0, "twice in one night");
    }
    set_clock(0, (14, 0, 0));
    banner(
        4,
        &["Use it or lose it · 70% left, resets tomorrow", "70% still on the table · resets tomorrow"],
        "Week resets tomorrow · 70% unused",
        || give(10.0, 4, 30.0, 20 * 60),
    );
    // Not connected goes before everything, as before.
    give(100.0, 42, 45.0, 3 * DAY);
    app::with_app(|a| a.set_connected(false));
    check(alert() == (4, "Limits not connected".into()), format!("{:?}", alert()));
    app::with_app(|a| a.set_connected(true));
    app::CLOCK_OFFSET.with(|o| o.set(chrono::Duration::zero()));
    settle();
}

/// The tip shows until the first collapse.
fn tip() {
    begin(63, "Tip until the first collapse");
    prefs::update(|s| s.pill = None);
    for (i, want) in [
        "Tip: double-click empty space to shrink me",
        "Psst · double-click empty space to collapse",
    ]
    .iter()
    .enumerate()
    {
        // Away and back, for another line.
        give(100.0, 42, 45.0, 3 * DAY);
        app::VARIANT.with(|v| v.set(Some(i)));
        calm();
        check(alert() == (4, want.to_string()), format!("{:?}", alert()));
        keep_banner();
    }
    playful(false);
    check(alert().1 == "Tip: double-click empty space to collapse", format!("{:?}", alert()));
    keep_banner();
    playful(true);
    BANNERS.with(|b| {
        let gap = [0xFFu8; 340 * 3 * 6];
        let mut out = Vec::new();
        for p in b.borrow().iter() {
            out.extend_from_slice(p);
            out.extend_from_slice(&gap);
        }
        save("62-banners.png", 340, out.len() as u32 / (340 * 3), &out);
    });
}

fn choose_size(size: WidgetSize) {
    prefs::update(|s| s.size = size);
    ui().set_size_label(size.label().into());
    place::fit_main(&ui());
}

/// The tallest panel on this screen: scale, size, place.
fn check_screen(name: &str, screen: FakeScreen, size: WidgetSize) {
    let ui = ui();
    let (area, dpi) = screen;
    let logical = (area.3 - area.1) as f32 / dpi;
    let want = scale::fit(size.factor(), logical);
    let own = ui.window().scale_factor() / dpi;
    let s = ui.window().size();
    note(format!(
        "{name}, {}: {:.1}%; panel {} px of {} px",
        size.label(),
        own * 100.0,
        s.height,
        area.3 - area.1
    ));
    check((own - want).abs() < 1e-3, format!("{name}: {own} instead of {want}"));
    let content = place::main_size(&ui, ui.window().scale_factor());
    check((s.width as i32, s.height as i32) == content, format!("{name}: window {s:?}, content {content:?}"));
    check(
        scale::TALLEST * own * dpi <= (area.3 - area.1) as f32,
        format!("{name}: 755 px do not fit"),
    );
    check_inside(name);
}

/// The panel at 85 %, as high as its content, on the real screen.
fn check_small(what: &str) {
    let ui = ui();
    let (w, p) = (ui.window(), ui.window().position());
    let dpi = crate::window::scale_at(p.x + 100, p.y + 100);
    let content = place::main_size(&ui, dpi * 0.85);
    note(format!("{what}: {:?} at {}, Windows {dpi}", w.size(), w.scale_factor()));
    check((w.scale_factor() - dpi * 0.85).abs() < 1e-3, format!("{what}: not 85 %"));
    check((w.size().width as i32, w.size().height as i32) == content, format!("{what}: not {content:?}"));
    check_inside(what);
}

pub fn run() {
    let dragged = Rc::new(Cell::new(0));
    let mut s = Script::new()
        .then(1500, || {
            begin(59, "Start, collapse and expand with Widget size: Small");
            check_small("start");
            let (right, top, _) = crate::window::top_right().unwrap_or_default();
            let r = shown_rect();
            check((r.2, r.1) == (right, top), format!("not in the top-right corner: {r:?}, {right}, {top}"));
            check(ui().get_ready() && ui().get_size_label() == "Small", "not ready");
            pill::collapse(&ui());
        })
        .then(1000, || {
            let p = pill_window();
            let dpi = crate::window::scale_at(100, 100);
            check((p.window().scale_factor() - dpi).abs() < 1e-3, "pill is not at 100 %");
            check(p.window().size().width == (216.0 * dpi).round() as u32, "pill has another size");
            let want = crate::window::top_right().map(|t| (t.0, t.1));
            check(pill::anchor() == want, format!("pill at {:?}, not {want:?}", pill::anchor()));
            click(p.window(), PILL);
        })
        .then(1600, || {
            check_small("opened");
            choose_size(WidgetSize::Medium);
        })
        .then(500, || {
            FAKE_SCREEN.with(|f| f.set(Some(ROOMY)));
            prefs::update(|s| s.pill = Some(settings::Position { x: 100, y: 100 }));
            put(900, 100);
            place::fit_main(&ui());
        })
        // 60. The menu's pages.
        .then(600, || {
            begin(60, "Menu and Settings");
            let (h, sf) = (height(), ui().window().scale_factor());
            note(format!("panel {h:.0} px at {sf}"));
            check(sf == 1.0 && h <= scale::TALLEST, "not the panel of the design");
            click(ui().window(), MORE);
        })
        .then(500, || {
            compare("menu-open");
            menu(SETTINGS);
        })
        .then(300, || {
            check(ui().get_menu_open() && ui().get_menu_settings(), "Settings not open");
            leave(ui().window());
        })
        .then(300, || {
            compare("menu-settings");
            menu(STARTUP);
            check(ui().get_menu_open() && ui().get_launch_at_startup(), "General item closed the menu");
            menu(STARTUP);
            menu(PLAYFUL);
            check(ui().get_menu_open() && !ui().get_playful() && !saved().playful, "Playful not off");
        })
        .then(200, || {
            snap("60-playful-off", ui().window());
            menu(PLAYFUL);
            check(ui().get_playful() && saved().playful, "Playful not on again");
            menu(BACK);
        })
        .then(200, || {
            check(ui().get_menu_open() && !ui().get_menu_settings(), "not back on the main page");
            menu(SETTINGS);
        })
        .then(200, || {
            check(ui().get_menu_settings(), "Settings not open again");
            click(ui().window(), OUTSIDE_MENU);
        })
        .then(400, || click(ui().window(), MORE))
        .then(400, || {
            check(ui().get_menu_open() && !ui().get_menu_settings(), "opens on Settings");
            click(ui().window(), OUTSIDE_MENU);
            calm();
            ui().set_show_models(false);
        })
        .then(600, || click(ui().window(), MORE))
        .then(500, || {
            compare("models-hidden-menu");
            menu(261.0);
        })
        .then(300, || leave(ui().window()))
        .then(300, || {
            compare("menu-settings-compact");
            click(ui().window(), (20.0, 340.0));
            ui().set_bar_view(true);
        })
        // The shortest panel.
        .then(600, || click(ui().window(), MORE))
        .then(500, || {
            snap("60-menu-shortest", ui().window());
            note(format!("shortest panel {:.0} px, menu ends at 338", height()));
            check(height() >= 338.0, "menu runs past the shortest panel");
            click(ui().window(), (20.0, 340.0));
            ui().set_bar_view(false);
            ui().set_show_models(true);
        });

    // 61. Widget size, from the menu: Medium, Large, Small, Medium.
    s = s.then(600, || {
        begin(61, "Widget size");
        compare("size-medium");
        click(ui().window(), MORE);
    });
    for size in [WidgetSize::Large, WidgetSize::Small, WidgetSize::Medium] {
        let row = Rc::new(Cell::new((0.0, 0)));
        let row2 = row.clone();
        s = s
            .then(500, move || {
                let w = ui();
                let w = w.window();
                let right = w.position().x + w.size().width as i32;
                row.set((w.position().y as f32 + SIZE * w.scale_factor(), right));
                menu(SIZE);
            })
            .then(400, move || {
                let u = ui();
                let w = u.window();
                let label = u.get_size_label().to_string();
                check(u.get_menu_open(), "menu closed");
                check(saved().size == size && label == size.label(), format!("\"{label}\" saved as {:?}", saved().size));
                check((w.scale_factor() - size.factor()).abs() < 1e-3, format!("scale {}", w.scale_factor()));
                let (y, right) = row2.get();
                let now = w.position().y as f32 + SIZE * w.scale_factor();
                note(format!("{label}: {:?}, row moved {:.0} px", w.size(), now - y));
                check((now - y).abs() <= 2.0, "the row left the pointer");
                check(w.position().x + w.size().width as i32 == right, "right edge moved");
                snap(&format!("61-menu-{}", label.to_lowercase()), w);
            });
    }
    s = s.then(100, || {
        click(ui().window(), OUTSIDE_MENU);
        leave(ui().window());
    });
    for (size, name) in [(WidgetSize::Small, "size-small"), (WidgetSize::Large, "size-large")] {
        s = s.then(500, move || choose_size(size)).then(500, move || compare(name));
    }
    s = s
        .then(100, || choose_size(WidgetSize::Medium))
        // 62, 63. Banners.
        .then(500, notices)
        .then(200, tip)
        .then(200, || {
            compare("notice-tip");
            app::VARIANT.with(|v| v.set(Some(0)));
            rush();
        })
        // The rings have no animation of their own for new limits.
        .then(500, || {
            compare("notice-pace");
            set_clock(5, (2, 0, 0));
            settle();
            use_claude();
            ui().global::<Theme>().invoke_toggle();
        })
        .then(800, || {
            compare("notice-late-night");
            ui().global::<Theme>().invoke_toggle();
            pass(notice::LATE_NIGHT_SECS);
            settle();
            app::CLOCK_OFFSET.with(|o| o.set(chrono::Duration::zero()));
            settle();
        });

    // 64. Lock position. Nothing is really dragged: that is Windows' part.
    let (d1, d2, d3) = (dragged.clone(), dragged.clone(), dragged.clone());
    let drag = |win: &slint::Window, at: (f32, f32)| {
        press(win, at);
        hover(win, (at.0 + 12.0, at.1));
        release(win, (at.0 + 12.0, at.1));
        leave(win);
    };
    s = s
        .then(300, move || {
            begin(64, "Lock position");
            let (a, b) = (d1.clone(), d1.clone());
            ui().on_start_drag(move |_, _| a.set(a.get() + 1));
            pill_window().on_start_drag(move |_, _| b.set(b.get() + 1));
            drag(ui().window(), (200.0, 36.0));
            check(d1.get() == 1, "no drag while unlocked");
            click(ui().window(), MORE);
        })
        .then(400, || menu(LOCK))
        .then(400, move || {
            check(!ui().get_menu_open(), "menu did not close");
            check(ui().get_locked() && saved().locked, "not locked or not saved");
            drag(ui().window(), (200.0, 36.0));
            check(d2.get() == 1, "panel dragged while locked");
            click(ui().window(), MORE);
        })
        .then(500, || {
            snap("64-unlock", ui().window());
            // 65. Collapse to pill, from the menu.
            begin(65, "Collapse to pill from the menu");
            check(saved().pill.is_none() && alert().0 == 4, "no tip before the first collapse");
            menu(COLLAPSE);
        })
        .then(190, || snap("65-collapse-190ms", ui().window()))
        .then(800, move || {
            check(pill::folded() && !ui().window().is_visible(), "not collapsed");
            frames("collapse", 20);
            check(alert().0 == 0, format!("tip stays: {:?}", alert()));
            // Locked: a press that moves is no drag.
            let p = pill_window();
            press(p.window(), PILL);
            hover(p.window(), (PILL.0 + 12.0, PILL.1));
            check(d3.get() == 1, "pill dragged while locked");
            release(p.window(), (PILL.0 + 12.0, PILL.1));
        })
        .then(1600, || {
            check(!pill::folded(), "the pill did not open");
            check(saved().pill.is_some() && alert().0 == 0, "tip is back");
            click(ui().window(), MORE);
        })
        .then(400, || menu(LOCK))
        .then(400, || check(!ui().get_locked() && !saved().locked, "not unlocked"));

    // 66. Screens on which 755 px do not fit at every size.
    s = s.then(100, || {
        begin(66, "Scale follows the screen");
        give(10.0, 4, 98.0, 3 * DAY);
    });
    let screens: [(&'static str, FakeScreen); 4] = [
        ("1366x768 at 100%", ((0, 0, 1366, 768), 1.0)),
        ("1366x768 at 100%, taskbar", ((0, 0, 1366, 720), 1.0)),
        ("1920x1080 at 150%", ((0, 0, 1920, 1080), 1.5)),
        ("1920x1080 at 150%, taskbar", ((0, 0, 1920, 1008), 1.5)),
    ];
    for (i, (name, screen)) in screens.into_iter().enumerate() {
        for size in [WidgetSize::Small, WidgetSize::Medium, WidgetSize::Large] {
            s = s
                .then(50, move || {
                    FAKE_SCREEN.with(|f| f.set(Some(screen)));
                    choose_size(size);
                })
                .then(300, move || {
                    put(screen.0 .2 - 100, screen.0 .3 - 100);
                    place::fit_main(&ui());
                })
                .then(300, move || {
                    check_screen(name, screen, size);
                    if size == WidgetSize::Large {
                        snap(&format!("66-screen-{i}"), ui().window());
                    }
                });
        }
        // The other tab and the Connect screen have the same scale.
        s = s
            .then(50, || ui().set_tab(Tab::Stats))
            .then(300, move || {
                check_screen(&format!("{name}, Stats"), screen, WidgetSize::Large);
                ui().set_setup(true);
            })
            .then(300, move || {
                check_screen(&format!("{name}, Connect"), screen, WidgetSize::Large);
                ui().set_setup(false);
                ui().set_tab(Tab::Usage);
            })
            .then(300, || {});
    }
    s.then(100, || {
        FAKE_SCREEN.with(|f| f.set(None));
        choose_size(WidgetSize::Medium);
        check_real_untouched();
    })
    .then(300, finish)
    .play();
}
