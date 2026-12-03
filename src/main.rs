// `#![windows_subsystem = "windows"]` comes once the window exists.

use claude_usage::collector::{jsonl::JsonlReader, limits};
use claude_usage::format;
use claude_usage::store::{Range, UsageStore};
use std::time::Instant;

fn main() {
    let arg = std::env::args().nth(1);
    match arg.as_deref() {
        Some("--statusline") => std::process::exit(claude_usage::statusline::run()),
        Some("--summary") => summary(),
        _ => println!("Claude Usage Widget: no window yet. Try --summary."),
    }
}

/// Prints totals from the local history, to compare with Claude Code's `/stats`.
fn summary() {
    let Some(root) = claude_usage::projects_dir() else {
        eprintln!("Home folder not found.");
        return;
    };
    let started = Instant::now();
    let mut reader = JsonlReader::new();
    let mut store = UsageStore::new();
    store.add(reader.scan_dir(&root));
    let elapsed = started.elapsed();

    let limits = claude_usage::app_dir().and_then(|d| limits::load(&d.join(limits::FILE_NAME)));
    let now = chrono::Local::now();

    println!(
        "History: {} ({} events, read in {:.2?})",
        root.display(),
        store.events().len(),
        elapsed
    );
    println!();
    println!(
        "{:<28} {:>16} {:>12} {:>12} {:>16} {:>14}",
        "Model", "Total", "Input", "Output", "Cache read", "Cache write"
    );
    for (model, t) in store.totals_by_model() {
        println!(
            "{:<28} {:>16} {:>12} {:>12} {:>16} {:>14}",
            model,
            t.total(),
            t.input,
            t.output,
            t.cache_read,
            t.cache_write
        );
    }

    for range in [Range::AllTime, Range::Last30Days, Range::Last7Days] {
        let s = store.snapshot(limits, range, now);
        let st = &s.stats;
        println!();
        println!("== {} ==", range.label());
        for m in &s.models {
            println!(
                "  {:<12} {:>6}  In {} · Out {} · Cache {} / {}",
                m.name,
                format::share(m.share),
                format::compact(m.tokens.input),
                format::compact(m.tokens.output),
                format::compact(m.tokens.cache_read),
                format::compact(m.tokens.cache_write),
            );
        }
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
