// GUI exe: no console window. The status line bridge is a separate console
// exe: src/bin/bridge.rs.
// Tests keep the console, or their output is lost.
#![cfg_attr(not(test), windows_subsystem = "windows")]

mod app;
mod connect;
mod demo;
mod fold;
mod instance;
mod motion;
#[cfg(test)]
mod offscreen;
mod pill;
mod place;
mod press;
mod prefs;
mod scale;
#[cfg(feature = "selftest")]
mod selftest;
mod tray;
mod wave;
mod window;

use claude_usage::cache;
use claude_usage::collector::{jsonl::JsonlReader, limits, stats_cache};
use claude_usage::format;
use claude_usage::settings::{LimitView, Position, TabChoice, ThemeMode, WidgetSize};
use claude_usage::store::{Range, UsageStore};
use claude_usage::watcher;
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
        // The installer and the uninstaller (installer/claude-usage.iss).
        Some("--quit") => {
            window::attach_parent_console();
            let q = instance::quit(QUIT_WAIT);
            println!(
                "{}",
                match q {
                    instance::Quit::NotRunning => "Claude Usage is not running.",
                    instance::Quit::Ended => "Claude Usage saved and ended.",
                    instance::Quit::TooOld => "A Claude Usage older than 1.0 runs; it does not know --quit.",
                    instance::Quit::StillRunning => "Claude Usage still runs.",
                }
            );
            std::process::exit(q.code());
        }
        Some("--disconnect") => {
            window::attach_parent_console();
            std::process::exit(disconnect_command());
        }
        Some("--forget-startup") => {
            window::attach_parent_console();
            std::process::exit(forget_startup());
        }
        Some("--demo") => {
            let Some(demo) = args.get(1).and_then(|a| demo::parse(a)) else {
                window::attach_parent_console();
                eprintln!(
                    "Usage: --demo <main|normal|near|session|both|many|one|two|focus|waiting>[,bar][,dark][,stats][,hidden][,menu][,pill][,setup][,off]"
                );
                std::process::exit(2);
            };
            if let Err(e) = run_window(Some(demo)) {
                window::attach_parent_console();
                eprintln!("Claude Usage could not open its window: {e}");
                std::process::exit(1);
            }
        }
        #[cfg(feature = "selftest")]
        Some("--selftest") => {
            // The "Main" demo's data, or files watched for real;
            // choices saved to a test folder.
            let Some(mode) = selftest::prepare(args.get(1).map(String::as_str)) else {
                std::process::exit(2);
            };
            // Single instance, as a normal start.
            if instance::claim(show_requested, quit_requested) == instance::Start::Second {
                std::process::exit(2);
            }
            let demo = if mode.real_files() {
                None
            } else {
                demo::parse("main")
            };
            let opened = run_window(demo);
            std::process::exit(selftest::exit_code(opened.is_ok()));
        }
        // A normal start; also `--minimized`, the Run entry's argument (it
        // shows the widget as it was left: window or pill).
        _ => {
            if instance::claim(show_requested, quit_requested) == instance::Start::Second {
                return;
            }
            if let Err(e) = run_window(None) {
                window::attach_parent_console();
                eprintln!("Claude Usage could not open its window: {e}");
                std::process::exit(1);
            }
        }
    }
}

/// Page opened by "Open usage in browser".
const USAGE_URL: &str = "https://claude.ai/settings/usage";

/// How long `--quit` waits for the widget to end.
const QUIT_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// `--disconnect`: the menu's Disconnect without the window (the
/// uninstaller asks first). Exit code 0: done, or nothing to do; 1: an
/// error; 2: the widget still runs (it would write its settings over ours).
fn disconnect_command() -> i32 {
    if instance::running() {
        eprintln!("Claude Usage is running. Exit it first (or run --quit).");
        return 2;
    }
    prefs::load(false);
    match connect::disconnect_files() {
        Ok(true) => {
            println!("Disconnected: Claude Code's status line is the one from before Connect again.");
            0
        }
        Ok(false) => {
            println!("Not connected: nothing changed.");
            0
        }
        Err(e) => {
            eprintln!("Disconnect failed: {e}");
            1
        }
    }
}

/// `--forget-startup`: removes the Run entry only if it starts an exe in
/// this exe's folder (the uninstaller). Exit code 0, or 1 on an error.
fn forget_startup() -> i32 {
    let folder = match std::env::current_exe() {
        Ok(exe) => exe.parent().map(std::path::Path::to_path_buf).unwrap_or_default(),
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    let entry = claude_usage::startup::RunEntry::from_env();
    match entry.forget_if_in(&folder) {
        Ok(true) => {
            println!("Launch at startup removed (it started {}).", folder.display());
            0
        }
        Ok(false) => {
            println!("Launch at startup left as it is (it does not start {}).", folder.display());
            0
        }
        Err(e) => {
            eprintln!("Launch at startup could not be removed: {e}");
            1
        }
    }
}

thread_local! {
    /// The window, for the tray's handlers (UI thread only).
    static UI: std::cell::RefCell<Option<slint::Weak<AppWindow>>> = const { std::cell::RefCell::new(None) };
    /// Whether the tray icon exists: without it, hiding the window would
    /// leave no way back.
    static HAS_TRAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(crate) fn ui() -> Option<AppWindow> {
    UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade()))
}

/// The widget window. `demo`: made-up data instead of the real files, and
/// choices are not saved.
fn run_window(demo: Option<demo::Demo>) -> Result<(), slint::PlatformError> {
    // Before the first window: no taskbar buttons.
    window::select_backend();
    let ui = AppWindow::new()?;
    UI.with(|u| *u.borrow_mut() = Some(ui.as_weak()));
    motion::wire!(&ui);
    fold::wire(&ui);
    wave::wire(&ui);

    // Saved choices.
    let settings = prefs::load(demo.is_some() && !selftest_active());
    // First run: the Connect screen. `--demo …,setup` shows it too.
    let first_run = match &demo {
        Some(d) if !selftest_active() => d.setup,
        _ => !settings.setup_done,
    };
    set_dark(&ui, settings.theme == ThemeMode::Dark);
    ui.set_bar_view(settings.view == LimitView::Bar);
    ui.set_tab(match settings.tab {
        TabChoice::Usage => Tab::Usage,
        TabChoice::Stats => Tab::Stats,
    });
    ui.set_show_models(settings.show_models);
    ui.set_pinned(settings.always_on_top);
    ui.set_launch_at_startup(settings.launch_at_startup);
    ui.set_locked(settings.locked);
    ui.set_playful(settings.playful);
    show_size(&ui, settings.size);
    scale::watch(&ui);
    // Keep the Run entry's path current, in case the exe was moved.
    // Not before the setup is done: Connect or Skip decides.
    if settings.setup_done && settings.launch_at_startup {
        let _ = prefs::apply_startup(true);
    }
    connect::init(&ui, &settings, first_run);

    // Limits and the footer time come from the bridge's limits.json,
    // kept current by the file watcher. `demo` is used up below.
    let demo_folded = demo
        .as_ref()
        .filter(|_| !selftest_active())
        .map(|d| d.collapsed);
    let state = match demo {
        Some(d) => {
            ui.set_plan("Pro plan".into());
            ui.set_bar_view(d.bar_view);
            set_dark(&ui, d.dark);
            ui.set_tab(if d.stats { Tab::Stats } else { Tab::Usage });
            ui.set_show_models(!d.models_hidden);
            if d.off {
                ui.set_connected(false);
            }
            let state = app::App::new(&ui, d.limits, (settings.range, settings.stats_range), false);
            state.borrow_mut().set_store(d.store);
            if d.focus.is_some() {
                state.borrow_mut().set_focus(d.focus);
            }
            if d.menu {
                ui.set_menu_open(true);
            }
            state
        }
        None => {
            let state = app::App::new(&ui, app::load_limits(), (settings.range, settings.stats_range), true);
            // The watcher thread reads the history (it can be large: off
            // the UI thread), then brings every new line and every
            // new limits.json.
            let weak = ui.as_weak();
            let send = move |change: watcher::Change| {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    // New limits mean a bridge at work: it may have been
                    // connected outside the widget.
                    if matches!(change, watcher::Change::Limits(_)) && !ui.get_connected() {
                        connect::refresh(&ui);
                    }
                    app::with_app(|a| a.apply(change));
                });
            };
            let watching = watcher::Sources::from_env()
                .map(|sources| watcher::spawn(sources, app::load_store, send.clone()).is_ok())
                .unwrap_or(false);
            if !watching {
                // No live updates, but still the data as it is now.
                std::thread::spawn(move || {
                    let store = app::load_store(&mut JsonlReader::new());
                    send(watcher::Change::Store(store));
                });
            }
            state
        }
    };
    app::install(state);

    let weak = ui.as_weak();
    ui.on_start_drag(move |x, y| {
        press::forget();
        // Leave Slint's event handling first: the drag sends it an event.
        let weak = weak.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade() {
                window::start_drag(ui.window(), slint::LogicalPosition::new(x, y));
                place::after_drag(save_main_position);
            }
        });
    });
    ui.on_theme_changed(|dark| {
        prefs::update(|s| {
            s.theme = if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            }
        });
    });
    let weak = ui.as_weak();
    ui.on_tab_changed(move || {
        let Some(ui) = weak.upgrade() else { return };
        let tab = match ui.get_tab() {
            Tab::Usage => TabChoice::Usage,
            Tab::Stats => TabChoice::Stats,
        };
        prefs::update(|s| s.tab = tab);
        // The Stats tab opens on the newest weeks.
        if tab == TabChoice::Stats {
            app::with_app(app::App::newest_page);
        }
    });
    let weak = ui.as_weak();
    ui.on_menu_action(move |action| {
        if let Some(ui) = weak.upgrade() {
            menu_action(&ui, action);
        }
    });
    // Double-click on the panel.
    let weak = ui.as_weak();
    ui.global::<Hover>().on_pressed(move |x, y| {
        let Some(ui) = weak.upgrade() else { return false };
        let second = !ui.get_setup() && press::is_second(x, y);
        if second {
            pill::collapse(&ui);
        }
        second
    });
    let weak = ui.as_weak();
    ui.on_content_resized(move || {
        if let Some(ui) = weak.upgrade() {
            place::fit_main(&ui);
        }
    });
    place::watch_screens();
    // Created once; collapsing only shows and hides it.
    pill::create(&ui)?;
    // Alt+F4 exits, like the Exit item.
    ui.window().on_close_requested(|| {
        exit();
        slint::CloseRequestResponse::HideWindow
    });

    // Keep it alive: dropping it removes the icon.
    let tray = tray::create(on_tray);
    HAS_TRAY.with(|h| h.set(tray.is_some()));

    let saved = settings
        .window
        .filter(|p| window::header_on_screen(p.x, p.y));
    // The Connect screen needs the main window.
    let start_folded = demo_folded.unwrap_or(settings.collapsed) && !first_run;
    if start_folded {
        // Only the pill: at its saved place, else at the main
        // window's corner nearest to the screen's.
        let panel = saved
            .map(|p| slint::PhysicalPosition::new(p.x, p.y))
            .or_else(|| place::main_default(&ui));
        let fallback = match panel {
            Some(p) => {
                let size = place::main_size(&ui, scale::at(p.x, p.y));
                (p.x, p.y, p.x + size.0, p.y + size.1)
            }
            None => (0, 0, 1, 1),
        };
        if let Some(p) = saved {
            ui.window()
                .set_position(slint::PhysicalPosition::new(p.x, p.y));
        }
        pill::start_folded(&ui, &settings, fallback);
    } else {
        // The window must exist first: before that Slint ignores the position.
        ui.show()?;
        match saved {
            Some(p) => ui.window().set_position(place::main_start(&ui, p.x, p.y)),
            None => {
                if let Some(p) = place::main_default(&ui) {
                    ui.window().set_position(p);
                }
            }
        }
    }
    #[cfg(feature = "selftest")]
    selftest::start();
    // Hiding the window (Close to tray) must not end the app.
    slint::run_event_loop_until_quit()?;
    drop(tray);
    ui.hide()
}

pub(crate) fn show_size(ui: &AppWindow, size: WidgetSize) {
    ui.set_size_label(size.label().into());
    ui.global::<Metrics>().set_choice(size.index());
}

/// Size › in the menu: that size, with its own layout. The panel's top-right
/// corner stays where it is.
fn choose_size(ui: &AppWindow, size: WidgetSize) {
    if prefs::get().size == size {
        return;
    }
    prefs::update(|s| s.size = size);
    reshape(ui, || {
        show_size(ui, size);
        app::with_app(app::App::relayout);
    });
}

/// Display › in the menu: tank or bar view.
fn choose_view(ui: &AppWindow, bar: bool) {
    if ui.get_bar_view() == bar {
        return;
    }
    prefs::update(|s| s.view = if bar { LimitView::Bar } else { LimitView::Tank });
    reshape(ui, || {
        ui.set_bar_view(bar);
        app::with_app(app::App::relayout);
    });
}

/// Another size or view: the top-right corner stays and the panel stays on
/// the screen. Its new place is saved once it has settled (the menu's room
/// is gone, the new height is known), and written once the charts have
/// replayed.
fn reshape(ui: &AppWindow, change: impl FnOnce()) {
    place::keep_corner(ui, change);
    ui.invoke_replay();
    let weak = ui.as_weak();
    slint::Timer::single_shot(std::time::Duration::from_millis(400), move || {
        let Some(p) = weak.upgrade().and_then(|ui| place::own_place(&ui)) else { return };
        prefs::update_soon(|s| s.window = Some(Position { x: p.x, y: p.y }));
    });
}

/// Runs a ⋮ menu item. The menu has closed already
/// (ui/app.slint).
fn menu_action(ui: &AppWindow, action: MenuAction) {
    match action {
        MenuAction::OpenBrowser => {
            // A self-test only looks at the menu.
            if !selftest_active() {
                let _ = open::that_detached(USAGE_URL);
            }
        }
        MenuAction::ShowTank => choose_view(ui, false),
        MenuAction::ShowBar => choose_view(ui, true),
        MenuAction::SizeCompact => choose_size(ui, WidgetSize::Compact),
        MenuAction::SizeStandard => choose_size(ui, WidgetSize::Standard),
        MenuAction::SizeSpacious => choose_size(ui, WidgetSize::Spacious),
        MenuAction::ToggleModels => {
            let show = !ui.get_show_models();
            ui.set_show_models(show);
            ui.invoke_replay();
            prefs::update(|s| s.show_models = show);
        }
        MenuAction::TogglePin => {
            let pinned = !ui.get_pinned();
            ui.set_pinned(pinned);
            pill::update(ui);
            prefs::update(|s| s.always_on_top = pinned);
        }
        MenuAction::ToggleLock => {
            let locked = !ui.get_locked();
            ui.set_locked(locked);
            pill::update(ui);
            prefs::update(|s| s.locked = locked);
        }
        MenuAction::Collapse => pill::collapse(ui),
        MenuAction::TogglePlayful => {
            let playful = !ui.get_playful();
            ui.set_playful(playful);
            prefs::update(|s| s.playful = playful);
            app::with_app(app::App::wake);
        }
        MenuAction::ToggleConnect => connect::toggle(ui),
        MenuAction::ToggleStartup => {
            let enabled = !ui.get_launch_at_startup();
            // The check keeps telling the truth if the registry refuses.
            if prefs::apply_startup(enabled).is_ok() {
                ui.set_launch_at_startup(enabled);
                prefs::update(|s| s.launch_at_startup = enabled);
            }
        }
        MenuAction::CloseToTray => {
            if HAS_TRAY.with(|h| h.get()) {
                // Also writes what waited for the animations to end.
                pill::hide(ui);
            }
        }
        MenuAction::Exit => exit(),
    }
}

/// Another start of the exe asked for the widget: as the tray's Show.
fn show_requested() {
    on_tray(tray::Action::Show);
}

/// `--quit` asked the widget to end (the installer): as Exit.
fn quit_requested() {
    on_tray(tray::Action::Exit);
}

pub(crate) fn on_tray(action: tray::Action) {
    let Some(ui) = ui() else {
        if action == tray::Action::Exit {
            exit();
        }
        return;
    };
    match action {
        tray::Action::Toggle if pill::widget_shown(&ui) => {
            // Without a tray icon nothing would bring it back.
            if HAS_TRAY.with(|h| h.get()) {
                pill::hide(&ui);
            }
        }
        tray::Action::Toggle | tray::Action::Show => show_widget(&ui),
        tray::Action::Exit => exit(),
    }
}

/// Shows the widget as it was left, panel or pill (the pill stays a pill),
/// or brings it to the front.
fn show_widget(ui: &AppWindow) {
    if pill::show_again() {
        return;
    }
    let was_hidden = !ui.window().is_visible();
    let _ = ui.show();
    place::fit_main(ui);
    window::bring_to_front(ui.window());
    if was_hidden {
        ui.invoke_replay();
    }
}

/// Saves everything and ends the event loop (Exit in the menu and the tray,
/// Alt+F4).
pub(crate) fn exit() {
    save_all();
    let _ = slint::quit_event_loop();
}

/// Writes what is not saved yet: the window's and the pill's place, the
/// usage cache and the choices that wait for the animations to end. Before
/// exit, and when Windows ends the session (`window::on_session_end`).
pub(crate) fn save_all() {
    if let Some(ui) = ui() {
        save_position(&ui);
    }
    app::with_app(app::App::save_cache);
    pill::save_pill_position();
    prefs::flush();
}

/// `--selftest` is running (src/selftest.rs).
pub(crate) fn selftest_active() -> bool {
    #[cfg(feature = "selftest")]
    return selftest::active();
    #[cfg(not(feature = "selftest"))]
    false
}

/// Sets the theme without the fade (start, demo).
pub(crate) fn set_dark(ui: &AppWindow, dark: bool) {
    ui.global::<Theme>().set_dark(dark);
    ui.global::<Clock>().set_theme(if dark { 1.0 } else { 0.0 });
}

/// Saves where the window is, while it is shown.
pub(crate) fn save_position(ui: &AppWindow) {
    if !ui.window().is_visible() {
        return;
    }
    let p = ui.window().position();
    prefs::update(|s| s.window = Some(Position { x: p.x, y: p.y }));
}

fn save_main_position() {
    if let Some(ui) = ui() {
        save_position(&ui);
    }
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
        // The widget's Models section leaves those days out.
        let shares: Vec<String> = s
            .models
            .iter()
            .map(|m| format!("{} {}", m.name, format::share(m.share)))
            .collect();
        if let Some(first) = s.daily.first() {
            println!("  Models section: from {}: {}", first.date, shares.join(", "));
        }
        println!();
        println!(
            "  Favorite model   {}",
            st.favorite_model
                .as_deref()
                .map_or_else(|| "-".into(), format::model_name)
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
