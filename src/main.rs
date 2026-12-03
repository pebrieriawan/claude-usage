// GUI exe: no console window. The status line bridge is a separate console
// exe: src/bin/bridge.rs.
#![windows_subsystem = "windows"]

mod app;
mod demo;
mod window;

use claude_usage::cache;
use claude_usage::collector::{jsonl::JsonlReader, limits, stats_cache};
use claude_usage::format;
use claude_usage::store::{Range, UsageStore};
use slint::ComponentHandle;
use std::time::Instant;

slint::include_modules!();

const ALL_RANGES: [Range; 3] = [Range::AllTime, Range::Last30Days, Range::Last7Days];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--summary") => {
            window::attach_parent_console();
            let ranges: Vec<Range> = match args.get(1) {
                None => ALL_RANGES.to_vec(),
                Some(a) => match Range::from_arg(a) {
                    Some(r) => vec![r],
                    None => {
                        eprintln!("Unknown range '{a}'. Use: --summary [7d|30d|all]");
                        std::process::exit(2);
                    }
                },
            };
            summary(&ranges);
        }
        Some("--demo") => {
            let Some(demo) = args.get(1).and_then(|a| demo::parse(a)) else {
                window::attach_parent_console();
                eprintln!(
                    "Usage: --demo <main|normal|near|session|both|many|focus|waiting>[,bar][,dark][,stats]"
                );
                std::process::exit(2);
            };
            if let Err(e) = run_window(Some(demo)) {
                window::attach_parent_console();
                eprintln!("Claude Usage could not open its window: {e}");
                std::process::exit(1);
            }
        }
        _ => {
            if let Err(e) = run_window(None) {
                window::attach_parent_console();
                eprintln!("Claude Usage could not open its window: {e}");
                std::process::exit(1);
            }
        }
    }
}

/// The widget window. `demo`: made-up data instead of the real files.
fn run_window(demo: Option<demo::Demo>) -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;

    // Limits and the footer time come from the bridge's limits.json;
    // live updates arrive with the file watcher later.
    let state = match demo {
        Some(d) => {
            ui.set_bar_view(d.bar_view);
            ui.global::<Theme>().set_dark(d.dark);
            if d.stats {
                ui.set_tab(Tab::Stats);
            }
            let state = app::App::new(&ui, d.limits);
            state.borrow_mut().set_store(d.store);
            if d.focus.is_some() {
                state.borrow_mut().set_focus(d.focus);
            }
            state
        }
        None => {
            let state = app::App::new(&ui, app::load_limits());
            // The history can be large: read it off the UI thread.
            let weak = ui.as_weak();
            std::thread::spawn(move || {
                let store = app::load_store();
                let _ = weak.upgrade_in_event_loop(move |_| {
                    app::with_app(|a| a.set_store(store));
                });
            });
            state
        }
    };
    app::install(state);

    let weak = ui.as_weak();
    ui.on_start_drag(move |x, y| {
        // Leave Slint's event handling first: the drag sends it an event.
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() {
                window::start_drag(ui.window(), slint::LogicalPosition::new(x, y));
            }
        });
    });
    // Saving the theme comes with the settings file later.
    ui.on_theme_changed(|_dark| {});
    // The ⋮ menu arrives later.
    ui.on_open_menu(|| {});

    // The window must exist first: before that Slint ignores the position.
    ui.show()?;
    window::move_to_top_right(ui.window(), 380.0);
    slint::run_event_loop()?;
    ui.hide()
}

/// Prints totals from the local history (plus `cache.json` and days only in
/// Claude Code's `stats-cache.json`), to compare with
/// Claude Code's `/stats`. Also updates `cache.json`.
fn summary(ranges: &[Range]) {
    let Some(root) = claude_usage::projects_dir() else {
        eprintln!("Home folder not found.");
        return;
    };
    let app_dir = claude_usage::app_dir();
    let cache_path = app_dir.as_ref().map(|d| d.join(cache::FILE_NAME));

    let started = Instant::now();
    let mut store = UsageStore::new();
    if let Some(days) = cache_path.as_deref().and_then(cache::load) {
        store.set_archive(days);
    }
    let mut reader = JsonlReader::new();
    store.add(reader.scan_dir(&root));
    let imported = claude_usage::claude_dir()
        .map(|d| store.import_missing(stats_cache::load(&d.join(stats_cache::FILE_NAME))))
        .unwrap_or(0);
    let elapsed = started.elapsed();

    let cache_note = match &cache_path {
        Some(p) => match cache::save(p, store.days()) {
            Ok(()) => format!("saved to {}", p.display()),
            Err(e) => format!("not saved ({e})"),
        },
        None => "not saved (no app folder)".into(),
    };
    let limits = app_dir.and_then(|d| limits::load(&d.join(limits::FILE_NAME)));
    let now = chrono::Local::now();
    let today = now.date_naive();

    println!(
        "History: {} ({} events, read in {:.2?})",
        root.display(),
        store.event_count(),
        elapsed
    );
    println!(
        "Cache:   {} days, {} only in cache ({} imported now from {}); {}",
        store.days().len(),
        store.cache_only_days(),
        imported,
        stats_cache::FILE_NAME,
        cache_note
    );

    for &range in ranges {
        let s = store.snapshot(limits, range, now);
        let st = &s.stats;
        println!();
        println!("== {} ==", range.label());
        println!(
            "  {:<26} {:>7} {:>16} {:>12} {:>12} {:>16} {:>14} {:>16}",
            "Model",
            "Share",
            "Total",
            "Input",
            "Output",
            "Cache read",
            "Cache write",
            "Total only*"
        );
        let totals = store.totals_by_model(range, today);
        let grand: u64 = totals.iter().map(|(_, t)| t.total()).sum();
        for (model, t) in &totals {
            let share = if grand == 0 {
                0.0
            } else {
                t.total() as f64 / grand as f64
            };
            println!(
                "  {:<26} {:>7} {:>16} {:>12} {:>12} {:>16} {:>14} {:>16}",
                model,
                format::share(share),
                t.total(),
                t.input,
                t.output,
                t.cache_read,
                t.cache_write,
                t.unsplit
            );
        }
        if totals.iter().any(|(_, t)| t.unsplit > 0) {
            println!("  * Days imported from stats-cache.json: total only, no split.");
        }
        println!();
        println!(
            "  Favorite model   {}",
            st.favorite_model.as_deref().unwrap_or("-")
        );
        println!(
            "  Total tokens     {} ({})",
            format::compact(st.tokens.total()),
            st.tokens.total()
        );
        println!("  Sessions         {}", st.sessions);
        println!("  Active days      {} / {}", st.active_days, st.span_days);
        println!(
            "  Most active day  {}",
            st.most_active_day
                .map(|(d, _)| format::short_date(d))
                .unwrap_or_else(|| "-".into())
        );
        println!(
            "  Longest session  {}",
            format::duration(st.longest_session_secs)
        );
        println!("  Longest streak   {}", format::days(st.longest_streak));
        println!("  Current streak   {}", format::days(st.current_streak));
        println!(
            "  Input {} · Output {} · Cache read {} · Cache write {}",
            format::compact(st.tokens.input),
            format::compact(st.tokens.output),
            format::compact(st.tokens.cache_read),
            format::compact(st.tokens.cache_write),
        );
    }

    println!();
    match limits {
        Some(l) => {
            let show = |label: &str, w: Option<limits::Window>| match w {
                Some(w) if !w.is_expired(now) => println!(
                    "{label}: {}% used, resets in {}",
                    format::percent(w.used_pct),
                    format::countdown((w.resets_at - now).num_seconds())
                ),
                _ => println!("{label}: Not started yet"),
            };
            show("Current session", l.five_hour);
            show("This week", l.seven_day);
            println!("Last updated {}", l.updated_at.format("%-I:%M %p"));
        }
        None => println!("Limits: Waiting for Claude Code…"),
    }
}
