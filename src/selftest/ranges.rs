//! `--selftest ranges` (steps 79-82): the Models and Stats
//! ranges apart and each saved; the Activity card in every widget size and
//! range (its view, the panel's height, the dates, the overview); the pages
//! of All time; the details under the pointer in each view.
//!
//! The Stats range and the pages are changed with clicks on the widget's own
//! buttons, through Slint's event path, as in the other steps.

use super::look::{choose_size, red};
use super::*;
use crate::Metrics;
use chrono::{Datelike, NaiveDate};
use claude_usage::settings::WidgetSize::{self, Compact, Spacious, Standard};
use claude_usage::store::Range;

const SIZES: [WidgetSize; 3] = [Compact, Standard, Spacious];
const RANGES: [Range; 3] = [Range::AllTime, Range::Last30Days, Range::Last7Days];

/// Days of history in `--demo long`: the first day is 450 days back.
const LONG_DAYS: i64 = 450;

fn metrics() -> (bool, f32, f32) {
    let win = ui();
    let m = win.global::<Metrics>();
    (m.get_compact(), m.get_pad(), m.get_width())
}

/// Top of the Activity card: under the header and the tabs.
fn card_top() -> f32 {
    if metrics().0 { 96.0 } else { 116.0 }
}

/// Where the Activity card's view begins (under its title row) and how wide
/// it is, logical pixels.
fn body() -> (f32, f32, f32) {
    let (_, pad, width) = metrics();
    (pad + 15.0, card_top() + 47.0, width - 2.0 * pad - 30.0)
}

/// Height of the view, without the card's padding.
fn body_height() -> f32 {
    let win = ui();
    let m = win.global::<Metrics>();
    let info = ui().get_activity();
    let legend = 10.0 + 14.0;
    match info.kind {
        0 => 20.0 + 7.0 * m.get_pitch() - (m.get_pitch() - m.get_cell()) + legend,
        1 => 19.0 + rows() as f32 * (m.get_day_height() + m.get_day_gap()) - m.get_day_gap() + legend,
        _ => 2.0 + m.get_tile() + 31.0 + legend,
    }
}

/// Rows of the Last 30 days calendar.
fn rows() -> usize {
    let info = ui().get_activity();
    (info.lead as usize + ui().get_heat_cells().row_count()).div_ceil(7)
}

/// The Activity card: left, top, right, bottom.
fn card() -> (f32, f32, f32, f32) {
    let (_, pad, width) = metrics();
    (pad, card_top(), width - pad, card_top() + 47.0 + body_height() + 15.0)
}

/// The range button of the Activity card.
fn stats_button() -> (f32, f32) {
    let (_, pad, width) = metrics();
    (width - pad - 24.0, card_top() + 24.0)
}

/// ‹ and › under the All time calendar.
fn page_buttons() -> ((f32, f32), (f32, f32)) {
    let win = ui();
    let m = win.global::<Metrics>();
    let (x, y, w) = body();
    let legend_y = y + 20.0 + 7.0 * m.get_pitch() - (m.get_pitch() - m.get_cell()) + 10.0;
    let right = x + w + 4.0;
    let span = ui().get_activity_span_width();
    let mid = legend_y + 7.0;
    ((right - 18.0 - 2.0 - span - 2.0 - 9.0, mid), (right - 9.0, mid))
}

/// Clicks the Stats range button until it shows `range`.
fn pick(range: Range) {
    for _ in 0..3 {
        if ui().get_stats_range_label() == range.label() {
            return;
        }
        click(ui().window(), stats_button());
    }
    check(ui().get_stats_range_label() == range.label(), format!("{} not reached", range.label()));
}

fn show_stats() {
    if ui().get_tab() != Tab::Stats {
        ui().set_tab(Tab::Stats);
    }
}

fn page() -> usize {
    app::with_app(|a| a.page()).unwrap_or(usize::MAX)
}

fn load(history: &str) {
    if let Some(d) = crate::demo::parse(history) {
        app::with_app(|a| a.set_store(d.store));
    }
}

fn today() -> NaiveDate {
    app::now().date_naive()
}

fn short(d: NaiveDate) -> String {
    claude_usage::format::short_date(d)
}

fn years(a: NaiveDate, b: NaiveDate) -> String {
    if a.year() == b.year() { a.year().to_string() } else { format!("{}–{}", a.year(), b.year()) }
}

/// Panel height at 100 %, for a
/// Last 30 days of 5 rows; a sixth row adds one more.
fn want_height(size: WidgetSize, range: Range, rows: usize) -> f32 {
    let (all, month, week, row) = match size {
        Compact => (639.0, 668.0, 584.0, 26.0),
        Standard => (683.0, 724.0, 622.0, 31.0),
        Spacious => (660.0, 648.0, 540.0, 36.0),
    };
    match range {
        Range::AllTime => all,
        Range::Last30Days => month + (rows as f32 - 5.0) * row,
        Range::Last7Days => week,
    }
}

/// Day of the Activity card under the pointer: the month view's row and
/// column, or the week view's tile (`row` 0). All time: week and weekday.
pub fn point_at(row: usize, col: usize) {
    let win = ui();
    let m = win.global::<Metrics>();
    let (x, y, w) = body();
    let at = match ui().get_activity().kind {
        0 => {
            let (cell, pitch) = (m.get_cell(), m.get_pitch());
            (x + 28.0 + col as f32 * pitch + cell / 2.0, y + 20.0 + row as f32 * pitch + cell / 2.0)
        }
        1 => {
            let (h, g) = (m.get_day_height(), m.get_day_gap());
            let cw = (w - 6.0 * g) / 7.0;
            (x + col as f32 * (cw + g) + cw / 2.0, y + 19.0 + row as f32 * (h + g) + h / 2.0)
        }
        _ => {
            let tile = m.get_tile();
            (x + col as f32 * (w - tile) / 6.0 + tile / 2.0, y + 2.0 + tile / 2.0)
        }
    };
    hover(ui().window(), at);
}

/// The day at that place (see `point_at`).
fn day_at(row: usize, col: usize) -> Option<crate::HeatCellData> {
    let info = ui().get_activity();
    let i = match info.kind {
        0 => col * 7 + row,
        1 => (row * 7 + col).checked_sub(info.lead as usize)?,
        _ => col,
    };
    ui().get_heat_cells().row_data(i)
}

/// The details card is where the design puts it for that day.
fn check_tip(what: &str, row: usize, col: usize) {
    let Some(d) = day_at(row, col) else {
        check(false, format!("{what}: no day there"));
        return;
    };
    let win = ui();
    let m = win.global::<Metrics>();
    let (x, y, w) = body();
    let idle = d.tokens.is_empty();
    let (tw, th) = match (idle, d.sessions.is_empty()) {
        (true, _) => (124.0, 50.0),
        (_, true) => (136.0, 51.0),
        _ => (136.0, 69.0),
    };
    let (left, top) = match ui().get_activity().kind {
        0 => {
            let (cell, pitch) = (m.get_cell(), m.get_pitch());
            let grid = 15.0 * pitch - (pitch - cell);
            let left = (28.0 + col as f32 * pitch + cell / 2.0 - tw / 2.0).clamp(2.0, 28.0 + grid + 8.0 - tw);
            let below = if row < 3 { cell + 6.0 } else if idle { -52.0 } else { -th - 3.0 };
            (x + left, y + 20.0 + row as f32 * pitch + below)
        }
        1 => {
            let (h, g) = (m.get_day_height(), m.get_day_gap());
            let cw = (w - 6.0 * g) / 7.0;
            let left = (col as f32 * (cw + g) + cw / 2.0 - tw / 2.0).clamp(0.0, w - tw);
            let at = y + 19.0 + row as f32 * (h + g);
            (x + left, if row < 2 { at + h + 6.0 } else { at - th - 6.0 })
        }
        _ => {
            let tile = m.get_tile();
            let left = (col as f32 * (w - tile) / 6.0 + tile / 2.0 - tw / 2.0).clamp(0.0, w - tw);
            (x + left, y + 2.0 + tile + 6.0)
        }
    };
    // It is found in the Activity card (the window around it has the same
    // white). Below the tiles it may reach past the card's lower edge, as in
    // the design: then it is seen up to there.
    let area = card();
    // The date without the year: "Wed, Oct 21".
    let date = d.date.to_string();
    let plain = date.split(", ").count() == 2 && !date.split(' ').any(|p| p.len() == 4 && p.parse::<u32>().is_ok());
    check(plain, format!("{what}: date \"{date}\" is not like \"Wed, Oct 21\""));
    let text = if idle { "No activity".to_string() } else { format!("Tokens {}, Sessions {}", d.tokens, d.sessions) };
    let bottom = (top + th).min(area.3 - 1.0);
    check_details(&format!("{what}: {date} ({text})"), area, (left, top, left + tw, bottom));
}

/// The panel and the window: as high as the content, inside the screen, on
/// one line at the bottom of the card, the right view, the right dates.
fn check_view(size: WidgetSize, range: Range) {
    let ui = ui();
    let name = format!("{}, {}", size.label(), range.label());
    let info = ui.get_activity();
    let today = today();
    let (kind, days) = match range {
        Range::AllTime => (0, 105),
        Range::Last30Days => (1, 30),
        Range::Last7Days => (2, 7),
    };
    check(info.kind == kind, format!("{name}: view {} instead of {kind}", info.kind));
    check(ui.get_heat_cells().row_count() == days, format!("{name}: {} days", ui.get_heat_cells().row_count()));
    check(ui.get_range_label() == "All time", format!("{name}: the Models range moved"));

    // Dates and the year next to the title.
    let (first, last) = match range {
        Range::AllTime => {
            let sunday = today - chrono::Duration::days(today.weekday().num_days_from_sunday() as i64);
            (sunday - chrono::Duration::weeks(14), today)
        }
        Range::Last30Days => (today - chrono::Duration::days(29), today),
        Range::Last7Days => (today - chrono::Duration::days(6), today),
    };
    let span = format!("{} – {}", short(first), short(last));
    check(info.span == span.as_str(), format!("{name}: \"{}\" instead of \"{span}\"", info.span));
    check(info.year == years(first, last).as_str(), format!("{name}: year \"{}\"", info.year));
    if range == Range::Last30Days {
        let lead = first.weekday().num_days_from_sunday() as i32;
        check(info.lead == lead, format!("{name}: {} empty days before the first, not {lead}", info.lead));
    }
    // The overview counts the range.
    let st = ui.get_stats();
    let of = match range {
        Range::AllTime => "/ 64".to_string(),
        Range::Last30Days => "/ 30".to_string(),
        Range::Last7Days => "/ 7".to_string(),
    };
    check(st.span == of.as_str(), format!("{name}: active days \"{} {}\", not \"{of}\"", st.active_days, st.span));

    // The height of the design, with this month's rows.
    let rows = if range == Range::Last30Days { rows() } else { 5 };
    let want = want_height(size, range, rows);
    let got = ui.get_content_height();
    note(format!(
        "{name}: panel {got:.0} px (design {want:.0}{}), \"{}\" {}, {}",
        if rows == 6 { ", 6 rows" } else { "" },
        info.year,
        info.span,
        st.active_days.to_string() + " " + st.span.as_str(),
    ));
    check((got - want).abs() <= 3.0, format!("{name}: {got} px high, not {want}"));
    check(got <= size.tallest(), format!("{name}: higher than the scale's {}", size.tallest()));
    let content = place::main_size(&ui, ui.window().scale_factor());
    let s = ui.window().size();
    check((s.width as i32, s.height as i32) == content, format!("{name}: window {s:?}, content {content:?}"));
    check_inside(&name);

    // The bottom row on one line: Less … More, then the dates (and ‹ ›).
    let (_, _, w) = body();
    let indent = if kind == 0 && !metrics().0 { 28.0 } else { 0.0 };
    let more_end = indent + 100.0 + 26.0;
    let right = if kind == 0 { w + 4.0 - 40.0 - ui.get_activity_span_width() } else { w - ui.get_activity_span_width() };
    check(right >= more_end + 4.0, format!("{name}: the dates do not fit beside \"More\" ({right:.0} < {more_end:.0})"));
}

pub fn run() {
    let mut s = Script::new()
        .then(1500, || {
            // 79. Each range on its own, each saved on its own.
            begin(79, "Models and Stats ranges apart");
            red();
            check(ui().get_tab() == Tab::Usage, "not on the Usage tab");
            click(ui().window(), RANGE);
        })
        .then(400, || {
            let (m, st) = (ui().get_range_label(), ui().get_stats_range_label());
            note(format!("Models button: Models \"{m}\", Stats \"{st}\""));
            check(m == "Last 30 days" && st == "All time", "the Models button moved the Stats range");
            let saved = saved();
            check((saved.range, saved.stats_range) == (Range::Last30Days, Range::AllTime), "not saved apart (Models)");
            click(ui().window(), STATS_TAB);
        })
        .then(1300, || {
            // `--demo main`: 63 days, the first 63 days ago.
            check(ui().get_stats().span == "/ 64", format!("Stats does not count all time: {}", ui().get_stats().span));
            click(ui().window(), stats_button());
        })
        .then(400, || {
            let (m, st) = (ui().get_range_label(), ui().get_stats_range_label());
            note(format!("Stats button: Models \"{m}\", Stats \"{st}\""));
            check(m == "Last 30 days" && st == "Last 30 days", "the Stats button moved the Models range");
            click(ui().window(), stats_button());
        })
        .then(400, || {
            let saved = saved();
            note(format!("saved: range {:?}, stats_range {:?}", saved.range, saved.stats_range));
            check((saved.range, saved.stats_range) == (Range::Last30Days, Range::Last7Days), "not saved apart (Stats)");
            check(ui().get_stats().span == "/ 7", "the overview does not count the Stats range");
            click(ui().window(), USAGE_TAB);
        })
        .then(1300, || {
            // Models back to All time: Stats stays at Last 7 days.
            click(ui().window(), RANGE);
            click(ui().window(), RANGE);
            check(ui().get_range_label() == "All time", "Models not back to All time");
            check(ui().get_stats_range_label() == "Last 7 days", "Stats changed with Models");
            let saved = saved();
            check((saved.range, saved.stats_range) == (Range::AllTime, Range::Last7Days), "not saved apart (back)");
            show_stats();
            pick(Range::AllTime);
        })
        .then(1300, || begin(80, "Three sizes × three ranges"));

    // 80. Every size, every range: the view, the height, the dates.
    for size in SIZES {
        for range in RANGES {
            s = s
                .then(50, move || {
                    choose_size(size);
                    show_stats();
                    pick(range);
                })
                .then(1300, move || {
                    check_view(size, range);
                    let name = format!("80-{}-{}", size.label().to_lowercase(), range.label().to_lowercase().replace(' ', "-"));
                    snap(&name, ui().window());
                });
        }
    }

    // 81. The pages of All time.
    let total = Rc::new(RefCell::new(String::new()));
    let years_seen = Rc::new(RefCell::new(Vec::<String>::new()));
    let (t, y) = (total.clone(), years_seen.clone());
    s = s
        .then(50, move || {
            begin(81, "All time a page at a time");
            choose_size(Standard);
            load("long");
            show_stats();
            pick(Range::AllTime);
            *t.borrow_mut() = ui().get_stats().total.to_string();
            y.borrow_mut().clear();
        })
        .then(1300, || {
            let info = ui().get_activity();
            check(page() == 0 && info.older && !info.newer, "newest page: ‹ on, › off");
            note(format!("page 0: {} {}", info.year, info.span));
            snap("81-page-0", ui().window());
            let _ = motion::record::take();
            click(ui().window(), page_buttons().0);
        });
    // The history spans four pages and a bit.
    for n in 1..=4usize {
        let (t, y) = (total.clone(), years_seen.clone());
        s = s
            .then(150, move || {
                check(ui().global::<Clock>().get_chart() < 1.0, format!("page {n}: the calendar does not come in again"));
            })
            .then(1200, move || {
                let want = n;
                let info = ui().get_activity();
                frames(&format!("page {}", page()), 20);
                check(page() == want, format!("‹ {n} times: page {}, not {want}", page()));
                check(ui().get_stats().total == t.borrow().as_str(), "a page changed the overview");
                note(format!("page {}: {} {}, ‹ {}, › {}", page(), info.year, info.span, info.older, info.newer));
                y.borrow_mut().push(info.year.to_string());
                if want == 4 {
                    // The oldest page starts on the week of the first day.
                    let first = today() - chrono::Duration::days(LONG_DAYS);
                    let sunday = first - chrono::Duration::days(first.weekday().num_days_from_sunday() as i64);
                    let starts = format!("{} – ", short(sunday));
                    check(info.span.starts_with(starts.as_str()), format!("oldest page: \"{}\", not from {starts}", info.span));
                    check(!info.older && info.newer, "oldest page: ‹ off, › on");
                    let lead = ui().get_heat_cells().row_data(0).map(|d| d.level);
                    note(format!("oldest page: first day {} (level {lead:?})", short(sunday)));
                    snap("81-page-oldest", ui().window());
                } else {
                    check(info.older && info.newer, format!("page {want}: ‹ and › on"));
                    snap(&format!("81-page-{want}"), ui().window());
                }
                let _ = motion::record::take();
                click(ui().window(), page_buttons().0);
            });
    }
    let y = years_seen.clone();
    s = s
        .then(400, move || {
            check(page() == 4, "‹ off still turned the page");
            check(near(ui().global::<Clock>().get_chart(), 1.0), "‹ off replayed the calendar");
            let years = y.borrow();
            check(years.iter().any(|y| y.contains('–')), format!("no page across New Year: {years:?}"));
            click(ui().window(), page_buttons().1);
        })
        .then(1300, || {
            check(page() == 3, format!("›: page {}, not 3", page()));
            // A new range, and back: the newest page.
            click(ui().window(), page_buttons().0);
        })
        .then(1300, || {
            check(page() == 4, "not on the oldest page");
            pick(Range::Last30Days);
            pick(Range::AllTime);
        })
        .then(1300, || {
            check(page() == 0, format!("another range: page {}, not the newest", page()));
            click(ui().window(), page_buttons().0);
        })
        .then(1300, || {
            check(page() == 1, "‹ did not turn the page");
            click(ui().window(), USAGE_TAB);
        })
        .then(600, || click(ui().window(), STATS_TAB))
        .then(1300, || {
            check(page() == 0, format!("Stats tab again: page {}, not the newest", page()));
            load("main");
        });

    // 82. The card under the pointer in each view and size.
    s = s.then(500, || begin(82, "Details in every view"));
    for size in SIZES {
        for range in RANGES {
            // Row and column (week and weekday in All time; tile in Last 7 days).
            let points: &'static [(&'static str, usize, usize)] = match range {
                Range::AllTime => &[("top right", 0, 14), ("bottom left", 6, 0), ("fourth row", 3, 8)],
                Range::Last30Days => &[("first row", 0, 6), ("second row", 1, 0), ("third row", 2, 3), ("last day", 9, 9)],
                Range::Last7Days => &[("first tile", 0, 0), ("middle tile", 0, 3), ("last tile", 0, 6)],
            };
            s = s.then(50, move || {
                choose_size(size);
                show_stats();
                pick(range);
            });
            for (n, &(what, row, col)) in points.iter().enumerate() {
                s = s
                    .then(if n == 0 { 1300 } else { 60 }, move || {
                        // The last day of Last 30 days: wherever it is.
                        let (row, col) = last_day(what, row, col);
                        point_at(row, col);
                    })
                    .then(60, move || {
                        let (row, col) = last_day(what, row, col);
                        let name = format!("{}, {}, {what}", size.label(), range.label());
                        check_tip(&name, row, col);
                        let file = format!("82-{}-{}-{}", size.label(), range.label(), what).to_lowercase().replace(' ', "-");
                        snap(&file, ui().window());
                        leave(ui().window());
                    });
            }
        }
    }
    s.then(300, || {
        let gone = details(card());
        check(gone.is_none(), format!("pointer gone: {gone:?}"));
        choose_size(Standard);
        pick(Range::AllTime);
        check_real_untouched();
        finish();
    })
    .play();
}

/// `(9, 9)` stands for the last day of Last 30 days.
fn last_day(what: &str, row: usize, col: usize) -> (usize, usize) {
    if what != "last day" {
        return (row, col);
    }
    let i = ui().get_activity().lead as usize + ui().get_heat_cells().row_count() - 1;
    (i / 7, i % 7)
}
