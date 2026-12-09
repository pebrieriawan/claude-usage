//! `--selftest look` (steps 59-67, 93-94): every picture in tests/look that shows the panel, the
//! menu's pages, the widget sizes, every banner, Lock position, Collapse to pill, the corner
//! collapse and expand turn about and the screen's edges (src/selftest/anchor.rs), and the scale
//! that follows the screen.
//!
//! The screen is a made-up one (`window::FAKE_SCREEN`), so each picture has the pixels of its PNG
//! in tests/look. Both are saved side by side (`target/selftest/60-*.png`): ours, then the
//! reference picture. Fonts differ (Segoe UI here, Inter there), so the check is on size and on the
//! share of pixels that are far apart.

use super::*;
use crate::window::{FakeScreen, FAKE_SCREEN};
use crate::{prefs, scale, MenuPage, Metrics};
use claude_usage::collector::jsonl::UsageEvent;
use claude_usage::collector::limits::{Limits, Window};
use claude_usage::notice;
use claude_usage::settings::WidgetSize::{self, Compact, Spacious, Standard};
use claude_usage::store::Range;
use claude_usage::watcher::Change;

/// 100 %, with room for every size.
pub(super) const ROOMY: FakeScreen = ((0, 0, 1920, 1040), 1.0);
/// Share of pixels that may differ strongly from the reference picture's.
const FAR_APART: f64 = 0.10;

// Rows of the menu's main page.
const DISPLAY: i32 = 0;
const SIZE: i32 = 1;
const MODELS: i32 = 2;
const ON_TOP: i32 = 3;
const LOCK: i32 = 4;
const COLLAPSE: i32 = 5;
const SETTINGS: i32 = 6;
// Places on the Settings page in Standard (menu-settings.png).
const BACK: f32 = 77.0;
const STARTUP: f32 = 144.0;
const PLAYFUL: f32 = 176.0;
const BROWSER: f32 = 234.0;

/// Height of a group title and of a row: the short menu has no titles.
fn menu_rows() -> (i32, i32) {
    let ui = ui();
    let short = ui.global::<Metrics>().get_compact() || (ui.get_tab() == Tab::Usage && !ui.get_show_models());
    if short { (0, 28) } else { (26, 32) }
}

/// Middle of a row of the main page.
fn row(i: i32) -> f32 {
    let (title, high) = menu_rows();
    let mut y = 5 + title + i * high + high / 2;
    if i >= 3 {
        y += 9 + title;
    }
    if i >= 6 {
        y += 9;
    }
    ui().global::<Metrics>().get_menu_top() + y as f32
}

/// Middle of a choice on the Display or Size page: under "‹ Title" and a line.
fn choice(i: i32) -> f32 {
    let (_, high) = menu_rows();
    ui().global::<Metrics>().get_menu_top() + (5 + high + 9 + i * high + high / 2) as f32
}

fn page() -> MenuPage {
    ui().get_menu_page()
}

/// The panel's top-right corner, physical pixels.
fn corner() -> (i32, i32) {
    let w = ui();
    let (p, s) = (w.window().position(), w.window().size());
    (p.x + s.width as i32, p.y)
}

fn menu_at(y: f32) {
    let x = ui().get_content_width() - 120.0;
    click(ui().window(), (x, y));
}

fn menu(i: i32) {
    menu_at(row(i));
}

/// The ⋮ button.
fn more() {
    let w = ui().get_content_width();
    let at = if ui().global::<Metrics>().get_compact() { (w - 30.0, 28.0) } else { (w - 36.0, 36.0) };
    click(ui().window(), at);
}

/// Beside the menu: closes it.
fn outside() {
    click(ui().window(), (8.0, 300.0));
}

/// Width, height, RGB.
pub type Picture = (u32, u32, Vec<u8>);

pub fn rgb(win: &slint::Window) -> Option<Picture> {
    motion::record::skip_next();
    let b = win.take_snapshot().ok()?;
    let bg = [0xE9u32, 0xE9, 0xEC];
    let px = b.as_slice().iter().flat_map(|p| {
        let a = p.a as u32;
        let on = |c: u8, b: u32| ((c as u32 * a + b * (255 - a) + 127) / 255) as u8;
        [on(p.r, bg[0]), on(p.g, bg[1]), on(p.b, bg[2])]
    });
    Some((b.width(), b.height(), px.collect()))
}

fn design(name: &str) -> Option<Picture> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/look").join(format!("{name}.png"));
    let mut dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = dec.read_info().ok()?;
    let mut buf = vec![0; r.output_buffer_size()?];
    let i = r.next_frame(&mut buf).ok()?;
    let n = i.color_type.samples();
    let px = buf[..i.buffer_size()].chunks_exact(n).flat_map(|p| [p[0], p[n.min(3) / 2], p[n.min(3) - 1]]);
    Some((i.width, i.height, px.collect()))
}

pub fn cut(p: &Picture, at: (u32, u32), size: (u32, u32)) -> Picture {
    let (w, h) = (size.0.min(p.0 - at.0), size.1.min(p.1 - at.1));
    let px = (at.1..at.1 + h).flat_map(|y| {
        let i = ((y * p.0 + at.0) * 3) as usize;
        p.2[i..i + (w * 3) as usize].iter().copied()
    });
    (w, h, px.collect())
}

/// Checks `a` (ours) against `b` and saves them side by side.
fn side_by_side(name: &str, a: &Picture, b: &Picture) {
    let (w, h) = (a.0.min(b.0), a.1.min(b.1));
    let at = |p: &Picture, x: u32, y: u32| {
        let i = ((y * p.0 + x) * 3) as usize;
        [p.2[i], p.2[i + 1], p.2[i + 2]]
    };
    let far = (0..w * h)
        .filter(|i| {
            let (p, q) = (at(a, i % w, i / w), at(b, i % w, i / w));
            p.iter().zip(q).any(|(p, q)| p.abs_diff(q) > 64)
        })
        .count() as f64
        / (w * h) as f64;
    note(format!("{name}: {}x{} (design {}x{}), {:.1}% far apart", a.0, a.1, b.0, b.1, far * 100.0));
    check(far <= FAR_APART, format!("{name}: does not look like the design"));

    let gap = 12;
    let (tw, th) = (a.0 + gap + b.0, a.1.max(b.1));
    let mut out = vec![0x80u8; (tw * th * 3) as usize];
    for (p, left) in [(a, 0), (b, a.0 + gap)] {
        for y in 0..p.1 {
            let to = ((y * tw + left) * 3) as usize;
            let from = (y * p.0 * 3) as usize;
            let n = (p.0 * 3) as usize;
            out[to..to + n].copy_from_slice(&p.2[from..from + n]);
        }
    }
    save(&format!("60-{name}.png"), tw, th, &out);
}

/// The main window next to the reference picture of the same state.
fn compare(name: &str) {
    let (Some(a), Some(b)) = (rgb(ui().window()), design(name)) else {
        check(false, format!("{name}: no picture"));
        return;
    };
    // Text is a little higher or lower in the other font.
    check(a.0 == b.0 && a.1.abs_diff(b.1) <= 3, format!("{name}: another size than the design"));
    side_by_side(name, &a, &b);
}

pub fn save(file: &str, w: u32, h: u32, rgb: &[u8]) {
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
pub fn give(session: f32, s_mins: i64, week: f32, w_mins: i64) {
    let now = app::now();
    let w = |used_pct, mins: i64| {
        Some(Window { used_pct, resets_at: now + chrono::Duration::seconds(mins * 60 - 20) })
    };
    let l = Limits { five_hour: w(session, s_mins), seven_day: w(week, w_mins), updated_at: now };
    app::with_app(|a| a.apply(Change::Limits(Some(l))));
}

pub const DAY: i64 = 24 * 60;

/// No banner.
pub fn calm() {
    give(10.0, 4, 45.0, 3 * DAY);
}

/// The same, after any green line: the clock's jumps end limits too.
pub fn settle() {
    calm();
    pass(notice::RESET_SECS + 1);
    calm();
}

/// Moves the widget's clock on.
pub fn pass(secs: i64) {
    app::CLOCK_OFFSET.with(|o| o.set(o.get() + chrono::Duration::seconds(secs)));
    app::with_app(app::App::wake);
}

/// The session at 62 %, 25 minutes from its end.
pub fn rush() {
    give(31.5, 180, 45.0, 3 * DAY);
    pass(20 * 60);
    give(62.0, 160, 45.0, 3 * DAY);
}

pub fn use_claude() {
    let ts = app::now() - chrono::Duration::seconds(20);
    let e = UsageEvent { ts, session_id: format!("night-{}", ts.timestamp()), message: true, usage: None };
    app::with_app(|a| a.apply(Change::Events { events: vec![e], written: None }));
}

pub fn session_reset() {
    give(10.0, 1, 45.0, 3 * DAY);
    pass(41);
}

pub fn week_reset() {
    give(10.0, 4, 45.0, 1);
    pass(41);
}

pub fn red() {
    give(10.0, 4, 98.0, 11 * 60 + 44);
}

/// The Stats pictures in tests/look are of a Wednesday (Dec 2): the same weekday, so Last 30 days
/// starts on a Tuesday (5 rows) and Last 7 days on a Thursday. The days after it hold data that is
/// not shown yet.
fn on_wednesday() {
    use chrono::Datelike;
    let back = (Local::now().weekday().num_days_from_sunday() as i64 - 3).rem_euclid(7);
    set_clock(-back, (13, 48, 0));
    red();
}

fn disconnect() {
    ui().set_connected(false);
    app::with_app(|a| a.set_connected(false));
}

fn first_run() {
    prefs::update(|s| s.pill = None);
    calm();
}

fn late() {
    prefs::update(|s| s.late_night = None);
    set_clock(5, (2, 0, 0));
    settle();
    use_claude();
    // Its line of the history is in the future: the next scene reads it anew.
    HISTORY.with(|h| h.set(""));
}

pub fn choose_size(size: WidgetSize) {
    prefs::update(|s| s.size = size);
    crate::show_size(&ui(), size);
    app::with_app(app::App::relayout);
    place::fit_main(&ui());
}

/// What a picture in tests/look shows.
#[derive(Clone, Copy)]
struct Scene {
    png: &'static str,
    size: WidgetSize,
    bar: bool,
    dark: bool,
    hidden: bool,
    stats: bool,
    /// 1: open, 2: on its Settings page, 3: Display, 4: Size.
    menu: u8,
    /// History of a `--demo` scenario.
    history: &'static str,
    focus: Option<usize>,
    /// The pointer is on this day of the chart.
    day: Option<u32>,
    /// The Stats range, and the page of All time (past the oldest: the oldest).
    range: Range,
    page: usize,
    /// The pointer is on this day of the Activity card: row and column of the month view, the tile
    /// of the week view.
    cell: Option<(usize, usize)>,
    /// The limits (and the time).
    make: fn(),
}

const fn scene(png: &'static str) -> Scene {
    Scene {
        png,
        size: Standard,
        bar: false,
        dark: false,
        hidden: false,
        stats: false,
        menu: 0,
        history: "main",
        focus: None,
        day: None,
        range: Range::AllTime,
        page: 0,
        cell: None,
        make: calm,
    }
}

const fn red_scene(png: &'static str) -> Scene {
    Scene { make: red, ..scene(png) }
}

/// A Stats picture, on a Wednesday.
fn wednesday(s: Scene) -> Scene {
    Scene { stats: true, make: on_wednesday, ..s }
}

/// Every picture that shows one panel.
fn scenes() -> Vec<Scene> {
    let hidden = |png| Scene { hidden: true, ..scene(png) };
    let off = |png| Scene { make: disconnect, ..scene(png) };
    let compact = |png| Scene { size: Compact, ..scene(png) };
    let spacious = |png| Scene { size: Spacious, ..scene(png) };
    vec![
        red_scene("main-light"),
        Scene { dark: true, ..red_scene("main-dark") },
        scene("normal-no-alert"),
        Scene { make: || give(10.0, 4, 82.0, 11 * 60 + 44), ..scene("near-limit") },
        Scene { make: || give(92.0, 4, 45.0, 3 * DAY), ..scene("session-near-limit") },
        Scene { make: || give(92.0, 4, 98.0, 11 * 60 + 44), ..scene("both-near-limit") },
        Scene { make: session_reset, ..scene("session-reset") },
        Scene { make: week_reset, ..scene("weekly-reset") },
        Scene { history: "many", ..scene("many-models-top3") },
        Scene { history: "many", dark: true, ..scene("many-models-dark") },
        Scene { history: "many", focus: Some(1), ..scene("many-models-focus") },
        hidden("models-hidden"),
        Scene { menu: 1, ..hidden("models-hidden-menu") },
        Scene { menu: 2, ..hidden("menu-settings-compact") },
        Scene { menu: 1, ..red_scene("menu-open") },
        Scene { menu: 2, ..red_scene("menu-settings") },
        Scene { menu: 3, ..red_scene("menu-display") },
        Scene { menu: 4, ..red_scene("menu-size") },
        off("not-connected"),
        Scene { dark: true, ..off("not-connected-dark") },
        Scene { bar: true, ..off("not-connected-bar") },
        Scene { menu: 1, ..off("not-connected-menu") },
        Scene { bar: true, ..red_scene("bar-light") },
        Scene { bar: true, dark: true, ..red_scene("bar-dark") },
        Scene { bar: true, ..scene("bar-normal") },
        Scene { bar: true, menu: 1, ..red_scene("bar-menu-open") },
        Scene { bar: true, ..hidden("bar-models-hidden") },
        Scene { day: Some(10), ..red_scene("chart-hover") },
        Scene { day: Some(10), dark: true, ..red_scene("chart-hover-dark") },
        Scene { day: Some(49), history: "many", ..scene("chart-hover-many") },
        Scene { stats: true, ..red_scene("stats-light") },
        Scene { stats: true, dark: true, ..red_scene("stats-dark") },
        Scene { range: Range::Last30Days, ..wednesday(scene("stats-range-30")) },
        Scene { range: Range::Last30Days, dark: true, ..wednesday(scene("stats-range-30-dark")) },
        Scene { range: Range::Last7Days, ..wednesday(scene("stats-range-7")) },
        Scene { range: Range::Last7Days, dark: true, ..wednesday(scene("stats-range-7-dark")) },
        // Nov 23: row 3, column 1; Mon Nov 30: tile 4.
        Scene { range: Range::Last30Days, cell: Some((3, 1)), ..wednesday(scene("stats-range-hover")) },
        Scene { range: Range::Last7Days, cell: Some((0, 4)), dark: true, ..wednesday(scene("stats-range-hover-dark")) },
        Scene { page: 2, history: "long", ..wednesday(scene("stats-page-2")) },
        Scene { page: 3, history: "long", ..wednesday(scene("stats-page-cross-year")) },
        Scene { page: 99, history: "long", ..wednesday(scene("stats-page-oldest")) },
        Scene { page: 99, history: "long", dark: true, ..wednesday(scene("stats-page-oldest-dark")) },
        Scene { make: rush, ..scene("notice-pace") },
        Scene { make: first_run, ..scene("notice-tip") },
        Scene { make: late, dark: true, ..scene("notice-late-night") },
        compact("size-compact"),
        Scene { make: red, dark: true, ..compact("size-compact-dark") },
        Scene { bar: true, ..compact("size-compact-bar") },
        Scene { menu: 1, ..compact("size-compact-menu") },
        Scene { menu: 1, bar: true, hidden: true, ..compact("size-compact-menu-grow") },
        Scene { stats: true, ..compact("size-compact-stats") },
        Scene { range: Range::Last30Days, ..wednesday(compact("size-compact-stats-30")) },
        Scene { range: Range::Last7Days, ..wednesday(compact("size-compact-stats-7")) },
        Scene { page: 99, history: "long", ..wednesday(compact("size-compact-stats-oldest")) },
        scene("size-standard"),
        spacious("size-spacious"),
        Scene { make: red, dark: true, ..spacious("size-spacious-dark") },
        Scene { bar: true, ..spacious("size-spacious-bar") },
        Scene { stats: true, ..spacious("size-spacious-stats") },
        Scene { range: Range::Last30Days, ..wednesday(spacious("size-spacious-stats-30")) },
        Scene { range: Range::Last7Days, ..wednesday(spacious("size-spacious-stats-7")) },
        Scene { history: "two", ..spacious("size-spacious-2-models") },
        Scene { history: "one", ..spacious("size-spacious-1-model") },
    ]
}

thread_local! {
    static HISTORY: Cell<&'static str> = const { Cell::new("main") };
}

fn set_look(s: Scene) {
    let ui = ui();
    ui.set_menu_open(false);
    leave(ui.window());
    // Ends the late-night line, which runs on the moved clock.
    pass(notice::LATE_NIGHT_SECS + 1);
    app::CLOCK_OFFSET.with(|o| o.set(chrono::Duration::zero()));
    app::VARIANT.with(|v| v.set(Some(0)));
    prefs::update(|s| s.pill = Some(settings::Position { x: 100, y: 100 }));
    ui.set_connected(true);
    app::with_app(|a| a.set_connected(true));
    settle();
    crate::set_dark(&ui, s.dark);
    ui.set_bar_view(s.bar);
    ui.set_show_models(!s.hidden);
    ui.set_tab(if s.stats { Tab::Stats } else { Tab::Usage });
    if HISTORY.with(|h| h.replace(s.history)) != s.history {
        if let Some(d) = crate::demo::parse(s.history) {
            app::with_app(|a| a.set_store(d.store));
        }
    }
    app::with_app(|a| a.set_focus(s.focus));
    choose_size(s.size);
    (s.make)();
    app::with_app(|a| a.set_stats(s.range, s.page));
    // `choose_size` sized the window for the height before the clock and the range of this scene;
    // if that height is the one before it, no change of the content's height is seen afterwards.
    place::fit_main(&ui);
}

fn add_scene(script: Script, s: Scene) -> Script {
    script
        .then(50, move || set_look(s))
        .then(500, move || {
            if s.menu > 0 {
                more();
            }
        })
        .then(400, move || {
            match s.menu {
                2 => menu(SETTINGS),
                3 => menu(DISPLAY),
                4 => menu(SIZE),
                _ => {}
            }
            if let Some(day) = s.day {
                point_chart(day as f32 / 62.0, 50.0);
            } else if let Some((row, col)) = s.cell {
                super::ranges::point_at(row, col);
            } else {
                leave(ui().window());
            }
        })
        .then(500, move || compare(s.png))
}

/// The status on the bars follows the banners' rules (saved as 60-bar-pace-status.png).
fn pace() {
    begin(60, "Status on the bars");
    let cases: [(&str, fn(), (i32, i32), i32); 5] = [
        ("normal", calm, (0, 0), 0),
        ("week too fast", || give(20.0, 180, 60.0, 4 * DAY + 22 * 60), (0, 1), 1),
        ("session too fast", rush, (1, 0), 1),
        ("almost at the limit", red, (0, 2), 2),
        ("not connected", disconnect, (0, 0), 4),
    ];
    let mut all = Vec::new();
    let mut size = (0, 0);
    for (what, make, want, level) in cases {
        set_look(Scene { bar: true, hidden: true, make, ..scene("") });
        let (s, w) = (ui().get_session(), ui().get_week());
        check((s.pace, w.pace) == want, format!("{what}: {:?}", (s.pace, w.pace)));
        check(alert().0 == level, format!("{what}: banner {:?}", alert()));
        check((s.elapsed < 0.0) == s.off && (w.elapsed < 0.0) == w.off, format!("{what}: mark"));
        ui().invoke_finish_charts();
        let Some(p) = rgb(ui().window()) else { return };
        let p = cut(&p, (20, 112), (320, 262));
        size = (p.0, size.1 + p.1);
        all.extend(p.2);
    }
    save("60-bar-pace-status.png", size.0, size.1, &all);
    // Not started: no mark and no status.
    set_look(Scene { bar: true, make: session_reset, ..scene("") });
    check(ui().get_session().elapsed < 0.0, "mark before the session");
}

/// The panel on this screen: scale, size, place.
fn check_screen(name: &str, screen: FakeScreen, size: WidgetSize, what: &str) {
    let tallest = if what == "Connect" { scale::CONNECT } else { size.tallest() };
    let ui = ui();
    let (area, dpi) = screen;
    let room = area.3 - area.1;
    let want = scale::fit(tallest, room as f32 / dpi);
    let own = ui.window().scale_factor() / dpi;
    let s = ui.window().size();
    note(format!(
        "{name}, {} ({what}): {:.1}%; panel {:.0} px at 100%, {} of {room} px here",
        size.label(),
        own * 100.0,
        ui.get_content_height(),
        s.height,
    ));
    check((own - want).abs() < 1e-3, format!("{name}: {own} instead of {want}"));
    let content = place::main_size(&ui, ui.window().scale_factor());
    check((s.width as i32, s.height as i32) == content, format!("{name}: window {s:?}, content {content:?}"));
    check(ui.get_content_height() <= tallest, format!("{name}: higher than {tallest}"));
    check(s.height as i32 <= room, format!("{name}: does not fit"));
    check_inside(name);
}

/// The Compact panel, as high as its content, on the real screen.
fn check_compact(what: &str) {
    let ui = ui();
    let (w, p) = (ui.window(), ui.window().position());
    let dpi = crate::window::scale_at(p.x + 100, p.y + 100);
    let content = place::main_size(&ui, w.scale_factor());
    note(format!("{what}: {:?} at {}, Windows {dpi}", w.size(), w.scale_factor()));
    check(w.scale_factor() <= dpi + 1e-3, format!("{what}: drawn bigger"));
    check(ui.get_content_width() == 300.0, format!("{what}: {} px wide", ui.get_content_width()));
    check((w.size().width as i32, w.size().height as i32) == content, format!("{what}: not {content:?}"));
    check_inside(what);
}

pub fn run() {
    let mut s = Script::new()
        .then(1500, || {
            begin(59, "Start, collapse and expand with Widget size: Compact");
            check_compact("start");
            let (right, top, _) = crate::window::top_right().unwrap_or_default();
            let r = shown_rect();
            check((r.2, r.1) == (right, top), format!("not in the top-right corner: {r:?}, {right}, {top}"));
            check(ui().get_ready() && ui().get_size_label() == "Compact", "not ready");
            pill::collapse(&ui());
        })
        .then(1000, || {
            let p = pill_window();
            let dpi = crate::window::scale_at(100, 100);
            check((p.window().scale_factor() - dpi).abs() < 1e-3, "pill is not at 100 %");
            let want = crate::window::top_right().map(|t| (t.0, t.1));
            check(pill::anchor() == want, format!("pill at {:?}, not {want:?}", pill::anchor()));
            click(p.window(), PILL);
        })
        .then(1600, || {
            check_compact("opened");
            choose_size(Standard);
        })
        .then(500, || {
            FAKE_SCREEN.with(|f| f.set(Some(ROOMY)));
            prefs::update(|s| s.pill = Some(settings::Position { x: 100, y: 100 }));
            put(900, 100);
            place::fit_main(&ui());
        })
        // 60. Each picture of the panel.
        .then(600, || begin(60, "As in tests/look"));
    for one in scenes() {
        s = add_scene(s, one);
    }
    s = menu_pages(s);
    s = sizes(s);
    s = short_panel(s);
    s = short_panel_choice(s);
    s = s
        // 63, 64. Banners, in both lengths.
        .then(500, red)
        .then(500, || {
            begin(63, "Banners");
            banners::run();
            banners::save_all("63-banners.png");
            choose_size(Compact);
            red();
        })
        .then(500, || {
            begin(64, "Banners in Compact");
            banners::run();
            banners::save_all("64-banners-compact.png");
            choose_size(Standard);
            prefs::update(|s| s.pill = None);
            app::with_app(app::App::wake);
        });
    s = lock(s);
    s = super::anchor::run(s);
    screens(s)
        .then(100, || {
            FAKE_SCREEN.with(|f| f.set(None));
            set_look(scene(""));
            check_real_untouched();
        })
        .then(300, finish)
        .play();
}

/// 61. The menu's pages, and which items close it: every choice, toggle and action does; only › and
/// ‹ change the page.
fn menu_pages(s: Script) -> Script {
    s.then(100, || {
        pace();
        begin(61, "Menu pages");
        set_look(scene(""));
    })
    .then(500, more)
    .then(400, || {
        check(ui().get_menu_open() && page() == MenuPage::Main, "menu not open on its main page");
        menu(SETTINGS);
    })
    .then(300, || {
        check(ui().get_menu_open() && page() == MenuPage::Settings, "Settings not open");
        menu_at(STARTUP);
        check(!ui().get_menu_open(), "Launch at startup kept the menu open");
        check(ui().get_launch_at_startup() && saved().launch_at_startup, "Launch at startup not on");
    })
    .then(400, more)
    .then(400, || {
        check(page() == MenuPage::Main, "opens on Settings");
        menu(SETTINGS);
    })
    .then(300, || {
        snap("61-settings-startup-on", ui().window());
        menu_at(STARTUP);
        check(!ui().get_launch_at_startup() && !saved().launch_at_startup, "Launch at startup not off");
    })
    .then(400, more)
    .then(300, || menu(SETTINGS))
    .then(300, || {
        menu_at(PLAYFUL);
        check(!ui().get_menu_open(), "Playful messages kept the menu open");
        check(!ui().get_playful() && !saved().playful, "Playful not off");
    })
    .then(400, more)
    .then(300, || menu(SETTINGS))
    .then(300, || {
        snap("61-playful-off", ui().window());
        menu_at(PLAYFUL);
        check(ui().get_playful() && saved().playful, "Playful not on again");
    })
    .then(400, more)
    .then(300, || menu(SETTINGS))
    .then(300, || {
        menu_at(BROWSER);
        check(!ui().get_menu_open(), "Open usage in browser kept the menu open");
    })
    .then(400, more)
    .then(300, || menu(SETTINGS))
    .then(200, || menu_at(BACK))
    .then(200, || {
        check(ui().get_menu_open() && page() == MenuPage::Main, "‹ Settings: not back on the main page");
        menu(DISPLAY);
    })
    .then(300, || {
        check(ui().get_menu_open() && page() == MenuPage::Display, "Display › did not open its page");
        menu_at(BACK);
    })
    .then(200, || {
        check(ui().get_menu_open() && page() == MenuPage::Main, "‹ Display: not back");
        menu(SIZE);
    })
    .then(300, || {
        check(ui().get_menu_open() && page() == MenuPage::Size, "Size › did not open its page");
        outside();
    })
    .then(400, more)
    .then(400, || {
        check(ui().get_menu_open() && page() == MenuPage::Main, "opens on Size");
        // Toggles on the main page.
        menu(MODELS);
        check(!ui().get_menu_open(), "Model usage kept the menu open");
        check(!ui().get_show_models() && !saved().show_models, "models not hidden");
    })
    .then(400, more)
    .then(400, || {
        snap("61-models-off", ui().window());
        menu(MODELS);
        check(ui().get_show_models() && saved().show_models, "models not shown again");
    })
    .then(400, more)
    .then(400, || {
        menu(ON_TOP);
        check(!ui().get_menu_open(), "Always on top kept the menu open");
        check(!ui().get_pinned() && !saved().always_on_top, "still on top");
    })
    .then(400, more)
    .then(400, || {
        snap("61-on-top-off", ui().window());
        menu(ON_TOP);
        check(ui().get_pinned() && saved().always_on_top, "not on top again");
    })
}

/// One choice on the Display or Size page, from a closed menu: the menu closes, the top-right
/// corner stays and the panel is on the screen.
fn pick(s: Script, name: &'static str, open: i32, i: i32, done: fn() -> bool) -> Script {
    let before = Rc::new(Cell::new((0, 0)));
    let (b1, b2) = (before.clone(), before);
    s.then(400, more)
        .then(400, move || {
            b1.set(corner());
            menu(open);
        })
        .then(300, move || {
            let want = if open == DISPLAY { MenuPage::Display } else { MenuPage::Size };
            check(ui().get_menu_open() && page() == want, format!("{name}: page not open"));
            snap(&format!("62-page-{}", name.to_lowercase()), ui().window());
            click(ui().window(), (ui().get_content_width() - 120.0, choice(i)));
            check(!ui().get_menu_open(), format!("{name}: menu still open"));
            check(done(), format!("{name}: not chosen or not saved"));
        })
        .then(600, move || {
            let w = ui();
            let now = corner();
            note(format!("{name}: {:?}, top-right corner {:?} → {now:?}", w.window().size(), b2.get()));
            check(now == b2.get(), format!("{name}: top-right corner moved"));
            check(!w.get_menu_grown(), format!("{name}: still grown"));
            let content = place::main_size(&w, w.window().scale_factor());
            let s = w.window().size();
            check((s.width as i32, s.height as i32) == content, format!("{name}: window {s:?}, content {content:?}"));
            // Each size's own width: Standard 350, Spacious 500.
            let want = match saved().size {
                Compact => 300.0,
                Standard => 350.0,
                Spacious => 500.0,
            };
            let physical = (want * w.window().scale_factor()).round() as u32;
            check(
                w.get_content_width() == want && s.width == physical,
                format!("{name}: {} px wide ({} physical), not {want}", w.get_content_width(), s.width),
            );
            check_inside(name);
            snap(&format!("62-{}", name.to_lowercase()), w.window());
        })
}

/// 62. Size and Display from their pages: the top-right corner stays, and near the screen's edges
/// the panel is moved back inside.
fn sizes(s: Script) -> Script {
    let mut s = s.then(600, || begin(62, "Size and Display"));
    s = pick(s, "Spacious", SIZE, 2, || saved().size == Spacious && ui().get_size_label() == "Spacious");
    s = pick(s, "Compact", SIZE, 0, || saved().size == Compact && ui().get_size_label() == "Compact");
    s = pick(s, "Bar", DISPLAY, 1, || ui().get_bar_view() && saved().view == settings::LimitView::Bar);
    s = pick(s, "Tank", DISPLAY, 0, || !ui().get_bar_view() && saved().view == settings::LimitView::Tank);
    s = pick(s, "Standard", SIZE, 1, || saved().size == Standard && ui().get_size_label() == "Standard");
    // Compact in the bottom-left corner, then Spacious: wider to the left, so it is moved right; up
    // as far as it is higher.
    let top = Rc::new(Cell::new(0));
    let t2 = top.clone();
    s.then(300, || set_look(Scene { size: Compact, ..scene("") }))
        .then(400, move || {
            let y = ROOMY.0 .3 - ui().window().size().height as i32;
            top.set(y);
            put(ROOMY.0 .0, y);
            place::fit_main(&ui());
        })
        .then(300, more)
        .then(400, || menu(SIZE))
        .then(300, || click(ui().window(), (ui().get_content_width() - 120.0, choice(2))))
        .then(600, move || {
            let w = ui();
            let (p, s) = (w.window().position(), w.window().size());
            let want = t2.get().min(ROOMY.0 .3 - s.height as i32);
            note(format!("Spacious from the bottom-left corner: {s:?} at {p:?}, was at y {}", t2.get()));
            check(saved().size == Spacious, "not Spacious");
            check(p.x == ROOMY.0 .0, "not against the left edge");
            check(p.y == want, format!("y {} instead of {want}", p.y));
            check_inside("Spacious from the bottom-left corner");
        })
        // The place is written once the charts have replayed.
        .then(1200, || {
            let p = ui().window().position();
            let kept = saved().window;
            check(kept == Some(settings::Position { x: p.x, y: p.y }), format!("place saved as {kept:?}"));
            set_look(scene(""));
        })
}

/// The short panel grows for its menu at the screen's bottom edge, and goes back.
fn short_panel(s: Script) -> Script {
    let home = Rc::new(Cell::new((0, 0)));
    let (h1, h2) = (home.clone(), home.clone());
    s.then(400, || set_look(Scene { bar: true, hidden: true, size: Compact, ..scene("") }))
        .then(500, || {
            put(900, ROOMY.0 .3 - ui().window().size().height as i32);
            place::fit_main(&ui());
        })
        .then(200, move || {
            let w = ui();
            h1.set((w.window().position().y, w.window().size().height as i32));
            more();
        })
        .then(60, || {
            let g = ui().global::<Clock>().get_panel_grow();
            check(g > 0.0 && g < 1.0, format!("the panel does not grow: {g}"));
            snap("62-grow-60ms", ui().window());
        })
        .then(500, move || {
            let w = ui();
            let (y, h) = (w.window().position().y, w.window().size().height as i32);
            note(format!("short panel: {} px at {}, with the menu {h} px at {y}", h2.get().1, h2.get().0));
            check(h == 340, format!("{h} px instead of 340"));
            check_inside("with the menu");
            check(!motion::running(), "still moving");
            outside();
        })
        .then(500, move || {
            let w = ui();
            let now = (w.window().position().y, w.window().size().height as i32);
            check(now == home.get(), format!("not back: {now:?} instead of {:?}", home.get()));
            set_look(scene(""));
        })
}

/// A choice from the menu of a short panel that moved up for it at the screen's bottom edge: the
/// panel goes back to its own place, not stays up.
fn short_panel_choice(s: Script) -> Script {
    let home = Rc::new(Cell::new((0, 0)));
    let (h1, h2) = (home.clone(), home.clone());
    s.then(400, || set_look(Scene { hidden: true, size: Compact, ..scene("") }))
        .then(500, || {
            put(900, ROOMY.0 .3 - ui().window().size().height as i32);
            place::fit_main(&ui());
        })
        .then(200, move || {
            h1.set(corner());
            more();
        })
        .then(500, move || {
            let y = ui().window().position().y;
            check(y < h2.get().1, format!("the panel did not move up for its menu: {y}"));
            menu(DISPLAY);
        })
        .then(300, || click(ui().window(), (ui().get_content_width() - 120.0, choice(1))))
        .then(700, move || {
            let w = ui();
            let (now, h) = (corner(), w.window().size().height as i32);
            let want = (home.get().0, home.get().1.min(ROOMY.0 .3 - h));
            note(format!("Bar from the grown menu: corner {now:?}, {h} px; was {:?}", home.get()));
            check(w.get_bar_view() && !w.get_menu_grown(), "not bar view, or still grown");
            check(now == want, format!("corner {now:?} instead of {want:?}"));
            check_inside("Bar from the grown menu");
            set_look(scene(""));
        })
}

/// 65, 66. Lock position and Collapse to pill. Nothing is really dragged: `--selftest drag` does
/// that (src/selftest/dragging.rs).
fn lock(s: Script) -> Script {
    let dragged = Rc::new(Cell::new(0));
    let (d1, d2, d3) = (dragged.clone(), dragged.clone(), dragged);
    let drag = |win: &slint::Window, at: (f32, f32)| {
        press(win, at);
        hover(win, (at.0 + 12.0, at.1));
        release(win, (at.0 + 12.0, at.1));
        leave(win);
    };
    s.then(300, move || {
        begin(65, "Lock position");
        let (a, b) = (d1.clone(), d1.clone());
        ui().on_start_drag(move |_, _| a.set(a.get() + 1));
        pill_window().on_start_drag(move |_, _| b.set(b.get() + 1));
        drag(ui().window(), (200.0, 36.0));
        check(d1.get() == 1, "no drag while unlocked");
        more();
    })
    .then(400, || menu(LOCK))
    .then(400, move || {
        check(!ui().get_menu_open(), "menu did not close");
        check(ui().get_locked() && saved().locked, "not locked or not saved");
        drag(ui().window(), (200.0, 36.0));
        check(d2.get() == 1, "panel dragged while locked");
        more();
    })
    .then(500, || {
        snap("65-unlock", ui().window());
        begin(66, "Collapse to pill from the menu");
        check(saved().pill.is_none() && alert().0 == 4, "no tip before the first collapse");
        menu(COLLAPSE);
    })
    .then(190, || snap("66-collapse-190ms", ui().window()))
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
        more();
    })
    .then(400, || menu(LOCK))
    .then(400, || check(!ui().get_locked() && !saved().locked, "not unlocked"))
}

/// 67. Screens on which the highest panel does not fit at every size.
fn screens(s: Script) -> Script {
    let mut s = s.then(100, || begin(67, "Scale follows the screen"));
    let screens: [(&'static str, FakeScreen); 4] = [
        ("1366x768 at 100%", ((0, 0, 1366, 768), 1.0)),
        ("1366x768 at 100%, taskbar", ((0, 0, 1366, 720), 1.0)),
        ("1920x1080 at 150%", ((0, 0, 1920, 1080), 1.5)),
        ("1920x1080 at 150%, taskbar", ((0, 0, 1920, 1008), 1.5)),
    ];
    for (i, (name, screen)) in screens.into_iter().enumerate() {
        for size in [Compact, Standard, Spacious] {
            s = s
                .then(50, move || {
                    FAKE_SCREEN.with(|f| f.set(Some(screen)));
                    // The highest Usage tab: bars and a banner.
                    set_look(Scene { size, bar: true, ..red_scene("") });
                })
                .then(300, move || {
                    put(screen.0 .2 - 100, screen.0 .3 - 100);
                    place::fit_main(&ui());
                })
                .then(300, move || {
                    check_screen(name, screen, size, "Usage");
                    snap(&format!("67-screen-{i}-{}", size.label().to_lowercase()), ui().window());
                    ui().set_tab(Tab::Stats);
                })
                .then(300, move || check_screen(name, screen, size, "Stats"));
        }
        // The Connect screen: always as Standard.
        s = s
            .then(50, || ui().set_setup(true))
            .then(300, move || {
                check(ui().get_content_width() == 350.0, "Connect screen is not 350 px wide");
                check_screen(name, screen, Standard, "Connect");
                ui().set_setup(false);
            })
            .then(300, || {});
    }
    s
}
